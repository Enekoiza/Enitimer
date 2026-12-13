//! Releases from GitHub, and replacing the running executable with one.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ureq::Agent;

use crate::update::{Release, Source, UpdateError};

const LATEST: &str = "https://api.github.com/repos/Enekoiza/Enitimer/releases/latest";
/// Far more than GitHub's description of a release takes.
const ANSWER_LIMIT: u64 = 1024 * 1024;
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// The repository's releases, and the executable they replace.
pub struct GitHub {
    exe: PathBuf,
}

impl GitHub {
    /// `None` if the path of the running executable is unknown, or in a
    /// development build, which a release must not overwrite.
    pub fn current() -> Option<Self> {
        if cfg!(debug_assertions) {
            return None;
        }
        // Asked now, before anything is renamed.
        std::env::current_exe().ok().map(|exe| Self { exe })
    }
}

impl Source for GitHub {
    fn latest(&self) -> Result<String, UpdateError> {
        let answer = fetch(&agent(ANSWER_TIMEOUT), LATEST, ANSWER_LIMIT)?;
        String::from_utf8(answer).map_err(|_| UpdateError::Invalid)
    }

    fn download(&self, release: &Release) -> Result<Vec<u8>, UpdateError> {
        fetch(&agent(DOWNLOAD_TIMEOUT), &release.url, release.size)
    }

    fn install(&self, bytes: &[u8]) -> Result<PathBuf, UpdateError> {
        replace(&self.exe, bytes).map_err(|_| UpdateError::Install)?;
        Ok(self.exe.clone())
    }
}

/// Puts `bytes` where the running executable is.
fn replace(exe: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // Next to it, so that a folder that cannot be written to fails here.
    let download = exe.with_extension("download");
    let replaced = fs::write(&download, bytes)
        .and_then(|()| make_executable(&download))
        .and_then(|()| self_replace::self_replace(&download));
    // Left over either way; there is nothing to do if it stays.
    let _ = fs::remove_file(&download);
    replaced
}

/// A file written now would not be allowed to run, and replaces one that was.
#[cfg(unix)]
fn make_executable(file: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(file, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_file: &Path) -> std::io::Result<()> {
    Ok(())
}

fn agent(timeout: Duration) -> Agent {
    Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(timeout))
        .build()
        .into()
}

/// The body of `url`, which must not be longer than `size` bytes.
fn fetch(agent: &Agent, url: &str, size: u64) -> Result<Vec<u8>, UpdateError> {
    let response = agent.get(url).call().map_err(|_| UpdateError::Network)?;
    // The reader fails on reaching its limit, so it gets one byte to spare.
    let body = response
        .into_body()
        .into_with_config()
        .limit(size.saturating_add(1))
        .read_to_vec()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => UpdateError::Corrupt,
            _ => UpdateError::Network,
        })?;
    if body.len() as u64 > size {
        return Err(UpdateError::Corrupt);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    /// Answers one request with `body` and returns the address to ask.
    fn serve(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/EniTimer.exe", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut request = BufReader::new(stream);
            let mut line = String::new();
            // The request has to be read before answering, or closing resets.
            while request.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let mut stream = request.into_inner();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            // The client may stop reading an oversized body.
            let _ = stream
                .write_all(head.as_bytes())
                .and_then(|()| stream.write_all(&body));
        });
        url
    }

    #[test]
    fn download_larger_than_ten_megabytes_is_read_whole() {
        let body = vec![7; 11 * 1024 * 1024];
        let size = body.len() as u64;
        let url = serve(body.clone());

        let read = fetch(&Agent::new_with_defaults(), &url, size).unwrap();

        assert_eq!(read.len(), body.len());
        assert!(read == body);
    }

    #[test]
    fn oversized_download_is_refused() {
        let url = serve(vec![7; 2048]);

        assert_eq!(
            fetch(&Agent::new_with_defaults(), &url, 1024),
            Err(UpdateError::Corrupt)
        );
    }
}
