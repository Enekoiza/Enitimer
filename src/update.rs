//! Updating the app from its GitHub releases.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The name of the executable attached to every release for this system.
#[cfg(windows)]
const ASSET: &str = "EniTimer.exe";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const ASSET: &str = "EniTimer-macos-arm64";
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const ASSET: &str = "EniTimer-macos-x64";
/// Anything downloaded from elsewhere is refused.
const DOWNLOADS: &str = "https://github.com/Enekoiza/Enitimer/releases/download/";

/// A release newer than the running version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub url: String,
    pub size: u64,
    /// SHA-256 in lowercase hexadecimal.
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateError {
    Network,
    /// GitHub's answer is not a release this app can install.
    Invalid,
    /// The download is not what the release describes.
    Corrupt,
    Install,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

/// The release described by `json`, if it is newer than `current`.
pub fn newer_release(json: &str, current: &str) -> Result<Option<Release>, UpdateError> {
    let answer: Answer = serde_json::from_str(json).map_err(|_| UpdateError::Invalid)?;
    let tag = answer.tag_name.strip_prefix('v').and_then(version);
    let (Some(latest), Some(current)) = (tag, version(current)) else {
        return Err(UpdateError::Invalid);
    };
    if latest <= current {
        return Ok(None);
    }

    let asset = answer
        .assets
        .into_iter()
        .find(|asset| asset.name == ASSET && asset.browser_download_url.starts_with(DOWNLOADS))
        .ok_or(UpdateError::Invalid)?;
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .ok_or(UpdateError::Invalid)?
        .to_ascii_lowercase();
    Ok(Some(Release {
        url: asset.browser_download_url,
        size: asset.size,
        sha256,
    }))
}

/// `major.minor.patch`, which compares in that order.
fn version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.split('.').map(|part| part.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// Whether `bytes` are the file the release describes.
pub fn verify(release: &Release, bytes: &[u8]) -> bool {
    let sha256: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    u64::try_from(bytes.len()) == Ok(release.size) && sha256 == release.sha256
}

/// Where releases come from and how this copy is replaced.
pub trait Source: Send + Sync {
    /// GitHub's description of the latest release.
    fn latest(&self) -> Result<String, UpdateError>;
    fn download(&self, release: &Release) -> Result<Vec<u8>, UpdateError>;
    /// Replaces this executable. Returns the path to start again.
    fn install(&self, bytes: &[u8]) -> Result<PathBuf, UpdateError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Downloading,
    /// A verified download is waiting to be installed.
    Ready,
    Failed(UpdateError),
}

/// Looks for a newer release and downloads it without blocking the caller.
pub struct Updater {
    source: Arc<dyn Source>,
    current: String,
    status: Status,
    /// News from the search under way.
    news: Option<Receiver<News>>,
    /// Held until it is installed.
    download: Option<Vec<u8>>,
}

enum News {
    Downloading,
    Done(Result<Option<Vec<u8>>, UpdateError>),
}

/// The newer executable, if there is one.
fn fetch(
    source: &dyn Source,
    current: &str,
    downloading: impl FnOnce(),
) -> Result<Option<Vec<u8>>, UpdateError> {
    let Some(release) = newer_release(&source.latest()?, current)? else {
        return Ok(None);
    };
    downloading();
    let bytes = source.download(&release)?;
    if !verify(&release, &bytes) {
        return Err(UpdateError::Corrupt);
    }
    Ok(Some(bytes))
}

impl Updater {
    pub fn new(source: Arc<dyn Source>, current: &str) -> Self {
        Self {
            source,
            current: current.to_owned(),
            status: Status::Idle,
            news: None,
            download: None,
        }
    }

    /// Starts a search unless one is under way. `wake` is called, from another
    /// thread, whenever there is news for `poll`.
    pub fn start(&mut self, wake: impl Fn() + Send + 'static) {
        if self.news.is_some() || self.download.is_some() {
            return;
        }
        let (sender, news) = mpsc::channel();
        let source = Arc::clone(&self.source);
        let current = self.current.clone();
        thread::spawn(move || {
            // Sending only fails once the app is gone.
            let result = fetch(source.as_ref(), &current, || {
                let _ = sender.send(News::Downloading);
                wake();
            });
            let _ = sender.send(News::Done(result));
            wake();
        });
        self.news = Some(news);
        self.status = Status::Checking;
    }

    /// The status as of the last `poll`.
    pub fn status(&self) -> Status {
        self.status
    }

    /// The status, after taking in any news.
    pub fn poll(&mut self) -> Status {
        while let Some(news) = &self.news {
            match news.try_recv() {
                Ok(News::Downloading) => self.status = Status::Downloading,
                Ok(News::Done(result)) => {
                    self.news = None;
                    self.status = match result {
                        Ok(None) => Status::UpToDate,
                        Ok(Some(bytes)) => {
                            self.download = Some(bytes);
                            Status::Ready
                        }
                        Err(error) => Status::Failed(error),
                    };
                }
                Err(TryRecvError::Empty) => break,
                // The thread died without an answer.
                Err(TryRecvError::Disconnected) => {
                    self.news = None;
                    self.status = Status::Failed(UpdateError::Network);
                }
            }
        }
        self.status
    }

    /// Installs the download, if one is ready. Returns the path to start again.
    pub fn install(&mut self) -> Option<PathBuf> {
        let bytes = self.download.take()?;
        match self.source.install(&bytes) {
            Ok(exe) => {
                self.status = Status::Idle;
                Some(exe)
            }
            Err(error) => {
                self.status = Status::Failed(error);
                None
            }
        }
    }
}

#[cfg(test)]
pub mod fake {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::Receiver;
    use std::thread;
    use std::time::{Duration, Instant};

    use sha2::{Digest, Sha256};

    use super::*;

    pub const NEW_EXE: &[u8] = b"new exe";
    pub const INSTALLED_AT: &str = r"C:\EniTimer\EniTimer.exe";

    /// A source that answers from memory and records what it is asked.
    pub struct FakeSource {
        pub latest: Result<String, UpdateError>,
        pub download: Vec<u8>,
        pub broken_install: bool,
        /// If set, `latest` waits for a message on it.
        pub gate: Mutex<Option<Receiver<()>>>,
        pub searches: AtomicUsize,
        pub installed: Mutex<Vec<Vec<u8>>>,
    }

    impl FakeSource {
        /// Offers `NEW_EXE` as release `version`.
        pub fn offering(version: &str) -> Self {
            let sha256: String = Sha256::digest(NEW_EXE)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            let answer = serde_json::json!({
                "tag_name": format!("v{version}"),
                "assets": [{
                    "name": ASSET,
                    "size": NEW_EXE.len(),
                    "digest": format!("sha256:{sha256}"),
                    "browser_download_url": format!("{DOWNLOADS}v{version}/{ASSET}"),
                }],
            });
            Self {
                latest: Ok(answer.to_string()),
                download: NEW_EXE.to_vec(),
                broken_install: false,
                gate: Mutex::new(None),
                searches: AtomicUsize::new(0),
                installed: Mutex::default(),
            }
        }
    }

    impl Source for FakeSource {
        fn latest(&self) -> Result<String, UpdateError> {
            self.searches.fetch_add(1, Ordering::SeqCst);
            if let Some(gate) = self.gate.lock().unwrap().take() {
                let _ = gate.recv();
            }
            self.latest.clone()
        }

        fn download(&self, _release: &Release) -> Result<Vec<u8>, UpdateError> {
            Ok(self.download.clone())
        }

        fn install(&self, bytes: &[u8]) -> Result<PathBuf, UpdateError> {
            if self.broken_install {
                return Err(UpdateError::Install);
            }
            self.installed.lock().unwrap().push(bytes.to_vec());
            Ok(PathBuf::from(INSTALLED_AT))
        }
    }

    /// Polls until the search is over.
    pub fn finish(updater: &mut Updater) -> Status {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let status = updater.poll();
            let busy = matches!(status, Status::Checking | Status::Downloading);
            if !busy || Instant::now() >= deadline {
                return status;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;

    use serde_json::{Value, json};

    use super::fake::{FakeSource, INSTALLED_AT, NEW_EXE, finish};
    use super::*;

    fn url() -> String {
        format!("{DOWNLOADS}v1.2.0/{ASSET}")
    }
    const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn asset() -> Value {
        json!({
            "name": ASSET,
            "size": 3,
            "digest": format!("sha256:{ABC_SHA256}"),
            "browser_download_url": url(),
        })
    }

    fn answer(tag: &str, assets: &[Value]) -> String {
        json!({ "tag_name": tag, "assets": assets }).to_string()
    }

    fn release() -> Release {
        Release {
            url: url(),
            size: 3,
            sha256: ABC_SHA256.to_owned(),
        }
    }

    #[test]
    fn newer_version_is_an_update() {
        for (tag, current) in [
            ("v1.2.0", "1.1.0"),
            ("v1.1.1", "1.1.0"),
            ("v2.0.0", "1.9.9"),
            ("v1.10.0", "1.9.0"),
        ] {
            assert_eq!(
                newer_release(&answer(tag, &[asset()]), current),
                Ok(Some(release())),
                "{tag} over {current}"
            );
        }
    }

    #[test]
    fn same_or_older_version_is_not() {
        for tag in ["v1.2.0", "v1.1.9", "v0.9.0"] {
            assert_eq!(
                newer_release(&answer(tag, &[asset()]), "1.2.0"),
                Ok(None),
                "{tag}"
            );
        }
        // Without an exe there is still nothing to complain about.
        assert_eq!(newer_release(&answer("v1.2.0", &[]), "1.2.0"), Ok(None));
        // A newer one proves the comparison is made at all.
        assert!(matches!(
            newer_release(&answer("v1.3.0", &[asset()]), "1.2.0"),
            Ok(Some(_))
        ));
    }

    #[test]
    fn rejects_malformed_tag() {
        for tag in ["", "latest", "v1.2", "v1.2.0.1", "v1.2.x", "v1.2.0-beta"] {
            assert_eq!(
                newer_release(&answer(tag, &[asset()]), "1.1.0"),
                Err(UpdateError::Invalid),
                "{tag:?}"
            );
        }
        assert_eq!(
            newer_release("not json", "1.1.0"),
            Err(UpdateError::Invalid)
        );
    }

    #[test]
    fn rejects_release_without_exe_or_digest() {
        let mut other_name = asset();
        other_name["name"] = json!("notes.txt");
        let mut no_digest = asset();
        no_digest["digest"] = Value::Null;
        let mut other_digest = asset();
        other_digest["digest"] = json!("md5:900150983cd24fb0d6963f7d28e17f72");

        for assets in [
            vec![],
            vec![other_name],
            vec![no_digest],
            vec![other_digest],
        ] {
            assert_eq!(
                newer_release(&answer("v1.2.0", &assets), "1.1.0"),
                Err(UpdateError::Invalid),
                "{assets:?}"
            );
        }
    }

    #[test]
    fn rejects_foreign_download_url() {
        for url in [
            "https://example.com/EniTimer.exe",
            "http://github.com/Enekoiza/Enitimer/releases/download/v1.2.0/EniTimer.exe",
            "https://github.com/someone/else/releases/download/v1.2.0/EniTimer.exe",
        ] {
            let mut foreign = asset();
            foreign["browser_download_url"] = json!(url);
            assert_eq!(
                newer_release(&answer("v1.2.0", &[foreign]), "1.1.0"),
                Err(UpdateError::Invalid),
                "{url}"
            );
        }
    }

    #[test]
    fn rejects_wrong_size_or_digest() {
        assert!(verify(&release(), b"abc"));
        assert!(!verify(&release(), b"abd"), "same size, other content");
        let longer = Release {
            size: 4,
            ..release()
        };
        assert!(!verify(&longer, b"abc"), "right digest, wrong size");
    }

    fn updater(source: FakeSource) -> (Updater, Arc<FakeSource>) {
        let source = Arc::new(source);
        (Updater::new(source.clone(), "1.2.0"), source)
    }

    #[test]
    fn reports_up_to_date() {
        let (mut updater, source) = updater(FakeSource::offering("1.2.0"));
        assert_eq!(updater.poll(), Status::Idle);

        updater.start(|| {});

        assert_eq!(finish(&mut updater), Status::UpToDate);
        assert_eq!(updater.install(), None);
        assert!(source.installed.lock().unwrap().is_empty());
    }

    #[test]
    fn downloads_and_verifies_newer_release() {
        let (mut newer, source) = updater(FakeSource::offering("1.3.0"));
        newer.start(|| {});

        assert_eq!(finish(&mut newer), Status::Ready);
        assert_eq!(newer.install(), Some(PathBuf::from(INSTALLED_AT)));
        assert_eq!(*source.installed.lock().unwrap(), [NEW_EXE.to_vec()]);

        let mut tampered = FakeSource::offering("1.3.0");
        tampered.download = b"new exf".to_vec();
        let (mut corrupt, source) = updater(tampered);
        corrupt.start(|| {});

        assert_eq!(finish(&mut corrupt), Status::Failed(UpdateError::Corrupt));
        assert_eq!(corrupt.install(), None);
        assert!(source.installed.lock().unwrap().is_empty());
    }

    #[test]
    fn reports_network_failure() {
        let mut offline = FakeSource::offering("1.3.0");
        offline.latest = Err(UpdateError::Network);
        let (mut updater, source) = updater(offline);
        let (sender, wakes) = mpsc::channel();

        updater.start(move || {
            let _ = sender.send(());
        });

        assert!(
            wakes
                .recv_timeout(std::time::Duration::from_secs(2))
                .is_ok()
        );
        assert_eq!(finish(&mut updater), Status::Failed(UpdateError::Network));

        // A failure does not stop the user from trying again.
        updater.start(|| {});
        finish(&mut updater);
        assert_eq!(source.searches.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn ignores_second_check_while_busy() {
        let (open, gate) = mpsc::channel();
        let slow = FakeSource::offering("1.2.0");
        *slow.gate.lock().unwrap() = Some(gate);
        let (mut updater, source) = updater(slow);

        updater.start(|| {});
        updater.start(|| {});

        assert_eq!(updater.poll(), Status::Checking);
        open.send(()).unwrap();
        assert_eq!(finish(&mut updater), Status::UpToDate);
        assert_eq!(source.searches.load(Ordering::SeqCst), 1);
    }
}
