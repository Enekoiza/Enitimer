//! One running copy per user: a lock file that the system releases when the
//! process ends, even after a crash, and a socket to ask that copy to show
//! itself.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::storage::Storage;

const POLL: Duration = Duration::from_millis(100);
pub const WAIT_FOR_WINDOW: Duration = Duration::from_secs(5);

/// Next to the countdowns the claim protects, so every copy of this user
/// finds the same files whatever its environment. `None` where there is no
/// data folder either.
fn path(name: &str) -> Option<PathBuf> {
    Some(Storage::default_path()?.with_file_name(name))
}

/// Held while this copy runs.
pub struct SingleInstance(
    #[expect(dead_code, reason = "closing it releases the lock")] Option<File>,
);

impl SingleInstance {
    /// `None` if another copy holds the claim.
    pub fn claim() -> Option<Self> {
        path("instance.lock").map_or(Some(Self(None)), |lock| Self::claim_at(&lock))
    }

    fn claim_at(lock: &Path) -> Option<Self> {
        // The data folder does not exist before the first save.
        if let Some(folder) = lock.parent() {
            let _ = fs::create_dir_all(folder);
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock);
        // Without a file there is no telling, so the app is let run.
        let Ok(file) = file else {
            return Some(Self(None));
        };
        match file.try_lock() {
            Err(TryLockError::WouldBlock) => None,
            _ => Some(Self(Some(file))),
        }
    }
}

/// Calls `on_show`, from a thread that lives as long as the process, each time
/// another copy asks this one to show itself. Returns whether it is listening.
pub fn listen_for_show(on_show: impl Fn() + Send + 'static) -> bool {
    path("instance.sock").is_some_and(|socket| listen_at(socket, on_show))
}

fn listen_at(socket: PathBuf, on_show: impl Fn() + Send + 'static) -> bool {
    // Whoever held the claim before left it behind, and only a copy holding the
    // claim gets here.
    let _ = fs::remove_file(&socket);
    let Ok(listener) = UnixListener::bind(&socket) else {
        return false;
    };
    thread::spawn(move || {
        for connection in listener.incoming() {
            if connection.is_ok() {
                on_show();
            }
        }
    });
    true
}

/// Asks the running copy to show itself, for up to `timeout`. That copy asks the
/// system to bring its window to the front, but macOS may leave it behind the
/// active app: since macOS 14 activation is cooperative, and this process exits
/// without yielding it. `title` is only needed on Windows.
pub fn show_running_copy(_title: &str, timeout: Duration) -> bool {
    path("instance.sock").is_some_and(|socket| show_at(&socket, timeout))
}

fn show_at(socket: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        // The first copy may not be listening yet.
        if UnixStream::connect(socket).is_ok() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::sync::mpsc;

    use super::*;

    fn unique(name: &str) -> PathBuf {
        env::temp_dir().join(format!("enitimer-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn only_one_copy_holds_the_claim() {
        let lock = unique("claim.lock");
        let first = SingleInstance::claim_at(&lock);
        assert!(first.is_some());
        assert!(SingleInstance::claim_at(&lock).is_none());
        drop(first);
        // A process spawned meanwhile by another test holds a copy of the file
        // until it executes, and the lock lasts as long as any copy does.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut claimed = SingleInstance::claim_at(&lock);
        while claimed.is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
            claimed = SingleInstance::claim_at(&lock);
        }
        assert!(claimed.is_some());
        let _ = fs::remove_file(lock);
    }

    #[test]
    fn a_second_copy_makes_the_first_show() {
        let socket = unique("show.sock");
        let (shown, asked) = mpsc::channel();
        assert!(listen_at(socket.clone(), move || {
            let _ = shown.send(());
        }));

        assert!(show_at(&socket, Duration::from_secs(2)));
        assert!(asked.recv_timeout(Duration::from_secs(2)).is_ok());
        let _ = fs::remove_file(socket);
    }

    #[test]
    fn nobody_to_show_gives_up() {
        assert!(!show_at(&unique("none.sock"), Duration::from_millis(150)));
    }
}
