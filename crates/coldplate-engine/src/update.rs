use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{io, thread};

use aws_lc_rs::digest::{Context, SHA256};
use coldplate_ipc::folders::Folders;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::package;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};

mod bundle;
mod switch;
pub mod trial;

use switch::Started;
pub use switch::{keep_files_here, keep_mount_to_itself, switch};

const RELEASES: &str = "https://api.github.com/repos/sknowledge1/Coldplate/releases?per_page=20";
const RELEASE_KEY: &str = include_str!("../../../packaging/release-key.pub");
const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);
const CHECK_AGAIN: Duration = Duration::from_secs(30 * 60);
const SERVICE_SETTLES: Duration = Duration::from_secs(5 * 60);
const SERVICE_LOOKS: Duration = Duration::from_secs(5);
pub const SERVICE_THREAD: &str = "update-service";
const MARKER: &str = "update-installed.json";
pub const SWITCH_OFF: &str = "COLDPLATE_DISABLE_AUTO_UPDATE";
const GITHUB_BUNDLE: bool = option_env!("COLDPLATE_GITHUB_BUNDLE").is_some();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Off,
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Installing,
    Installed,
    Restarting,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    #[default]
    Check,
    Download,
    Install,
}

#[derive(Debug, Clone, Default)]
pub struct Status {
    pub phase: Phase,
    pub version: String,
    pub percent: u8,
    pub page: String,
    pub problem: String,
    pub failed_at: Stage,
    pub can_install: bool,
    pub can_restart: bool,
}

enum Kind {
    AppImage(PathBuf),
    Flatpak,
}

enum Order {
    Check,
    Install,
    Restart,
    Automatic(bool),
}

pub struct Updater {
    orders: Sender<Order>,
    automatic: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
}

impl Updater {
    pub fn status(&self) -> Status {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn act(&self) {
        let status = self.status();
        let order = match status.phase {
            Phase::Idle | Phase::UpToDate | Phase::Failed => Order::Check,
            Phase::Available if status.can_install => Order::Install,
            Phase::Installed if status.can_restart => Order::Restart,
            _ => return,
        };
        let _ = self.orders.send(order);
    }

    pub fn set_automatic(&self, on: bool) {
        self.automatic.store(on, Ordering::Relaxed);
        let _ = self.orders.send(Order::Automatic(on));
    }
}

pub fn from_store() -> bool {
    std::env::var_os("FLATPAK_ID").is_some() && !GITHUB_BUNDLE
}

pub fn off_reason() -> Option<String> {
    if from_store() {
        return Some(tr("Updates come through the software centre."));
    }
    if std::env::var_os(SWITCH_OFF).is_some() {
        // i18n: {0} is the name of an environment variable
        return Some(trf(
            "Looking for new versions is turned off by {0}.",
            &[&SWITCH_OFF],
        ));
    }
    if kind().is_none() {
        return Some(tr("Update Coldplate the way you installed it."));
    }
    None
}

fn kind() -> Option<Kind> {
    match package::Kind::own()? {
        package::Kind::Flatpak => GITHUB_BUNDLE.then_some(Kind::Flatpak),
        package::Kind::AppImage => std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .map(Kind::AppImage),
    }
}

pub fn start(
    automatic: bool,
    folders: Option<&Folders>,
    report: impl Fn(Status) + Send + 'static,
) -> Updater {
    let (orders, received) = mpsc::channel();
    let status = Arc::new(Mutex::new(Status::default()));
    let updater = Updater {
        orders,
        automatic: Arc::new(AtomicBool::new(automatic)),
        status: Arc::clone(&status),
    };
    if off_reason().is_some() {
        report(Status::default());
        return updater;
    }
    let Some(kind) = kind() else {
        return updater;
    };
    let appimage = matches!(kind, Kind::AppImage(_));
    let wanted = Arc::clone(&updater.automatic);
    let mut worker = Worker::new(kind, move || wanted.load(Ordering::Relaxed), status, report);
    worker.marker = folders
        .filter(|_| appimage)
        .map(|folders| folders.state.with_file_name(MARKER));
    let _ = thread::Builder::new()
        .name("update".into())
        .spawn(move || worker.run(&received));
    updater
}

pub enum Told {
    Installed(Version),
    Refused(Version),
    Switch(Version),
    WentBack(String),
}

pub fn start_in_service(
    stop: Arc<AtomicBool>,
    automatic: impl Fn() -> bool + Send + 'static,
    busy: impl Fn() -> bool + Send + 'static,
    tell: impl Fn(Told) + Send + 'static,
) {
    if off_reason().is_some() {
        return;
    }
    let Some(kind) = kind() else {
        return;
    };
    let started = Started::now(&kind);
    let mut worker = Worker::new(kind, automatic, Arc::default(), |_| {});
    let running = worker.own.clone();
    let spawned = thread::Builder::new()
        .name(SERVICE_THREAD.into())
        .spawn(move || {
            let mut next = Instant::now() + SERVICE_SETTLES;
            let mut settled = false;
            if let Ok(version) = std::env::var(trial::WENT_BACK) {
                tell(Told::WentBack(version));
            }
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(SERVICE_LOOKS);
                if Instant::now() >= next && (worker.automatic)() {
                    let (installed, wait) = worker.check_in_service();
                    next = Instant::now() + wait;
                    if let Some(version) = installed {
                        settled = false;
                        tell(Told::Installed(version));
                    }
                }
                if busy() {
                    settled = false;
                } else if !settled && started.replaced(&worker.kind) {
                    settled = true;
                    if let Some(version) = worker.kind.installed()
                        && version != running
                    {
                        tell(if switch::refused(&version) {
                            Told::Refused(version)
                        } else {
                            Told::Switch(version)
                        });
                    }
                }
            }
        });
    if let Err(error) = spawned {
        eprintln!("cannot look for new versions: {error}");
    }
}

fn agent(longest: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(longest))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent(format!("Coldplate/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

struct Found {
    version: Version,
    page: String,
    package: Option<(String, u64)>,
    sums: Option<String>,
    signature: Option<String>,
}

impl Kind {
    fn asset(&self, version: &Version) -> String {
        match self {
            Self::AppImage(_) => format!("Coldplate-{version}-x86_64.AppImage"),
            Self::Flatpak => format!("Coldplate-{version}.flatpak"),
        }
    }

    fn installed(&self) -> Option<Version> {
        match self {
            Self::AppImage(image) => switch::version_of(image.as_os_str(), &["coldplated"]),
            Self::Flatpak => bundle::installed(),
        }
    }

    fn download_path(&self) -> Option<PathBuf> {
        match self {
            Self::Flatpak => bundle::download_path(),
            Self::AppImage(image) => {
                let name = image.file_name()?.to_string_lossy();
                Some(image.with_file_name(format!(".{name}.download")))
            }
        }
    }
}

fn turn() -> io::Result<Option<File>> {
    let Some(socket) = coldplate_ipc::socket_path() else {
        return Ok(None);
    };
    if let Some(folder) = socket.parent() {
        fs::create_dir_all(folder)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(socket.with_file_name("update.lock"))?;
    file.lock()?;
    Ok(Some(file))
}

fn sums_asset(version: &Version) -> String {
    format!("Coldplate-{version}-SHA256SUMS")
}

fn signature_asset(version: &Version) -> String {
    format!("{}.minisig", sums_asset(version))
}

fn newest(releases: Vec<Release>, own: &Version, kind: &Kind) -> Option<Found> {
    releases
        .into_iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.trim_start_matches('v')).ok()?;
            let asset = |name: &str| release.assets.iter().find(|asset| asset.name == name);
            let package = asset(&kind.asset(&version))
                .map(|asset| (asset.browser_download_url.clone(), asset.size));
            let sums = asset(&sums_asset(&version)).map(|asset| asset.browser_download_url.clone());
            let signature =
                asset(&signature_asset(&version)).map(|asset| asset.browser_download_url.clone());
            if matches!(kind, Kind::AppImage(_)) && (package.is_none() || sums.is_none()) {
                return None;
            }
            Some(Found {
                version,
                page: release.html_url,
                package,
                sums,
                signature,
            })
        })
        .filter(|found| found.version > *own)
        .max_by(|a, b| a.version.cmp(&b.version))
}

fn expected_sum(sums: &str, package: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (sum, name) = line.split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == package).then(|| sum.to_ascii_lowercase())
    })
}

fn release_comment(version: &Version) -> String {
    format!("Coldplate {version}")
}

fn signed_for(sums: &[u8], signature: &str, version: &Version) -> Result<(), String> {
    let refused = || {
        // i18n: {0} is a file name
        trf(
            "{0} is not signed with Coldplate's release key. The update was refused.",
            &[&sums_asset(version)],
        )
    };
    let key = PublicKey::decode(RELEASE_KEY).map_err(|_| refused())?;
    let signature = Signature::decode(signature).map_err(|_| refused())?;
    key.verify(sums, &signature, false).map_err(|_| refused())?;
    if signature.trusted_comment() != release_comment(version) {
        // i18n: {0} is a file name, {1} a version number
        return Err(trf(
            "{0} is signed for another version than {1}. The update was refused.",
            &[&sums_asset(version), version],
        ));
    }
    Ok(())
}

fn problem_of(error: &ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(403 | 429) => {
            tr("GitHub turns away too many questions in a row right now; try again in an hour.")
        }
        // i18n: {0} is an HTTP status number, such as 404
        ureq::Error::StatusCode(code) => trf("GitHub answered with status {0}.", &[code]),
        other => other.to_string(),
    }
}

enum Fetched {
    New,
    Installed,
}

#[derive(Serialize, Deserialize)]
struct Installed {
    from: String,
    to: String,
}

struct Worker {
    kind: Kind,
    automatic: Box<dyn Fn() -> bool + Send>,
    own: Version,
    status: Arc<Mutex<Status>>,
    report: Box<dyn Fn(Status) + Send>,
    found: Option<Found>,
    marker: Option<PathBuf>,
    api: ureq::Agent,
    files: ureq::Agent,
}

impl Worker {
    fn new(
        kind: Kind,
        automatic: impl Fn() -> bool + Send + 'static,
        status: Arc<Mutex<Status>>,
        report: impl Fn(Status) + Send + 'static,
    ) -> Self {
        Self {
            kind,
            automatic: Box::new(automatic),
            own: Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| Version::new(0, 0, 0)),
            status,
            report: Box::new(report),
            found: None,
            marker: None,
            api: agent(Duration::from_secs(30)),
            files: agent(Duration::from_secs(30 * 60)),
        }
    }

    fn check_in_service(&mut self) -> (Option<Version>, Duration) {
        self.check();
        let status = self
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match status.phase {
            Phase::Installed => {
                self.set(Phase::Idle, |_| {});
                let version = self.found.take().map(|found| found.version);
                if let Some(version) = &version {
                    self.own.clone_from(version);
                }
                return (version, CHECK_EVERY);
            }
            Phase::Failed => {
                eprintln!("cannot update Coldplate: {}", status.problem);
                if status.failed_at == Stage::Check {
                    return (None, CHECK_AGAIN);
                }
            }
            _ => {}
        }
        (None, CHECK_EVERY)
    }

    fn run(mut self, orders: &Receiver<Order>) {
        let failed = self.after_install();
        if !failed {
            self.set(Phase::Idle, |_| {});
        }
        let mut next = (self.automatic)().then(|| {
            if failed {
                Instant::now() + CHECK_EVERY
            } else {
                Instant::now()
            }
        });
        loop {
            let order = match next {
                Some(at) => match orders.recv_timeout(at.saturating_duration_since(Instant::now()))
                {
                    Ok(order) => order,
                    Err(RecvTimeoutError::Timeout) => {
                        next = Some(Instant::now() + CHECK_EVERY);
                        self.check();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match orders.recv() {
                    Ok(order) => order,
                    Err(_) => return,
                },
            };
            match order {
                Order::Check => self.check(),
                Order::Install if self.phase() == Phase::Available => self.download(false),
                Order::Restart if self.phase() == Phase::Installed => self.restart(),
                Order::Install | Order::Restart => {}
                Order::Automatic(on) => next = on.then(Instant::now),
            }
        }
    }

    fn phase(&self) -> Phase {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .phase
    }

    fn set(&self, phase: Phase, change: impl FnOnce(&mut Status)) {
        let status = {
            let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
            status.phase = phase;
            status.can_restart = matches!(self.kind, Kind::AppImage(_));
            change(&mut status);
            status.clone()
        };
        (self.report)(status);
    }

    fn fail(&self, stage: Stage, problem: String) {
        self.set(Phase::Failed, |status| {
            status.failed_at = stage;
            status.problem = problem;
        });
    }

    fn after_install(&self) -> bool {
        let Some(marker) = &self.marker else {
            return false;
        };
        let Ok(text) = fs::read_to_string(marker) else {
            return false;
        };
        let _ = fs::remove_file(marker);
        let Ok(installed) = serde_json::from_str::<Installed>(&text) else {
            return false;
        };
        if Version::parse(&installed.to).is_ok_and(|to| to > self.own) {
            self.fail(Stage::Install, self.without_effect(&installed.to));
            return true;
        }
        false
    }

    fn without_effect(&self, version: &str) -> String {
        // i18n: {0} and {1} are version numbers
        trf(
            "The update to Coldplate {0} did not take effect: this is still {1}.",
            &[&version, &self.own],
        )
    }

    fn look(&self) -> Result<Option<Found>, String> {
        let text = self
            .api
            .get(RELEASES)
            .header("Accept", "application/vnd.github+json")
            .call()
            .and_then(|mut response| response.body_mut().read_to_string())
            .map_err(|error| problem_of(&error))?;
        let releases: Vec<Release> =
            serde_json::from_str(&text).map_err(|error| error.to_string())?;
        Ok(newest(releases, &self.own, &self.kind))
    }

    fn check(&mut self) {
        if matches!(self.phase(), Phase::Installed | Phase::Restarting) {
            return;
        }
        self.set(Phase::Checking, |status| {
            status.problem.clear();
            status.page.clear();
        });
        match self.look() {
            Err(problem) => self.fail(Stage::Check, problem),
            Ok(None) => self.set(Phase::UpToDate, |_| {}),
            Ok(Some(found)) => {
                let can_install = found.package.is_some()
                    && found.sums.is_some()
                    && self.kind.download_path().is_some();
                let automatic = can_install
                    && (self.automatic)()
                    && !trial::refused(&self.kind, &found.version);
                self.set(
                    if automatic {
                        Phase::Downloading
                    } else {
                        Phase::Available
                    },
                    |status| {
                        status.version = found.version.to_string();
                        status.page.clone_from(&found.page);
                        status.can_install = can_install;
                        status.percent = 0;
                    },
                );
                self.found = Some(found);
                if automatic {
                    self.download(true);
                }
            }
        }
    }

    fn download(&self, automatic: bool) {
        let Some(found) = &self.found else {
            return;
        };
        let (Some((url, size)), Some(sums_url), Some(part)) =
            (&found.package, &found.sums, self.kind.download_path())
        else {
            self.set(Phase::Available, |status| status.can_install = false);
            return;
        };
        if !automatic {
            self.set(Phase::Downloading, |status| status.percent = 0);
        }
        let Some(signature_url) = &found.signature else {
            self.fail(
                Stage::Download,
                // i18n: {0} is a file name
                trf(
                    "The release has no signature, {0}. The update was refused.",
                    &[&signature_asset(&found.version)],
                ),
            );
            return;
        };
        let _turn = match turn() {
            Ok(turn) => turn,
            Err(error) => return self.fail(Stage::Download, error.to_string()),
        };
        let _ = fs::remove_file(&part);
        match self.fetch(&found.version, url, *size, sums_url, signature_url, &part) {
            Err(problem) => self.fail(Stage::Download, problem),
            Ok(Fetched::New) if automatic && !(self.automatic)() => {
                self.set(Phase::Available, |_| {});
            }
            Ok(Fetched::Installed) => self.set(Phase::Installed, |_| {}),
            Ok(Fetched::New) => {
                self.set(Phase::Installing, |_| {});
                match self.install(&found.version, &part) {
                    Ok(()) => self.set(Phase::Installed, |_| {}),
                    Err(problem) => self.fail(Stage::Install, problem),
                }
            }
        }
        let _ = fs::remove_file(part);
    }

    fn fetch(
        &self,
        version: &Version,
        url: &str,
        size: u64,
        sums_url: &str,
        signature_url: &str,
        part: &Path,
    ) -> Result<Fetched, String> {
        let sums = self
            .api
            .get(sums_url)
            .call()
            .and_then(|mut response| response.body_mut().read_to_vec())
            .map_err(|error| problem_of(&error))?;
        let signature = self
            .api
            .get(signature_url)
            .call()
            .and_then(|mut response| response.body_mut().read_to_string())
            .map_err(|error| problem_of(&error))?;
        signed_for(&sums, &signature, version)?;
        let package = self.kind.asset(version);
        let expected =
            expected_sum(&String::from_utf8_lossy(&sums), &package).ok_or_else(|| {
                // i18n: {0} and {1} are file names
                trf("{0} does not list {1}.", &[&sums_asset(version), &package])
            })?;
        if self.kind.installed().as_ref() == Some(version) {
            return Ok(Fetched::Installed);
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(part)
            .map_err(|error| {
                // i18n: {0} is a folder, {1} what the system said went wrong
                trf(
                    "Coldplate cannot save the update in {0}: {1}",
                    &[&part.parent().unwrap_or(part).display(), &error],
                )
            })?;
        let response = self
            .files
            .get(url)
            .call()
            .map_err(|error| problem_of(&error))?;
        let total = response.body().content_length().unwrap_or(size).max(1);
        let mut reader = response.into_body().into_reader();
        let mut digest = Context::new(&SHA256);
        let mut buffer = vec![0; 64 * 1024];
        let mut received: u64 = 0;
        let mut shown = 0;
        loop {
            let count = reader
                .read(&mut buffer)
                .map_err(|error| error.to_string())?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
            file.write_all(&buffer[..count])
                .map_err(|error| error.to_string())?;
            received += count as u64;
            let percent = (received * 100 / total).min(100) as u8;
            if percent != shown {
                shown = percent;
                self.set(Phase::Downloading, |status| status.percent = percent);
            }
        }
        let got: String = digest
            .finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if got != expected {
            return Err(tr(
                "The download does not match its checksum and was thrown away.",
            ));
        }
        if matches!(self.kind, Kind::AppImage(_)) {
            file.set_permissions(fs::Permissions::from_mode(0o755))
                .map_err(|error| error.to_string())?;
        }
        file.sync_all().map_err(|error| error.to_string())?;
        Ok(Fetched::New)
    }

    fn install(&self, version: &Version, part: &Path) -> Result<(), String> {
        let Kind::AppImage(image) = &self.kind else {
            return bundle::install(part);
        };
        if switch::version_of(part.as_os_str(), &["coldplated"]).as_ref() != Some(version) {
            return Err(self.without_effect(&version.to_string()));
        }
        trial::replace(image, part).map_err(|error| {
            // i18n: {0} is a file, {1} what the system said went wrong
            trf("Cannot replace {0}: {1}", &[&image.display(), &error])
        })?;
        if let Some(marker) = &self.marker {
            let installed = Installed {
                from: self.own.to_string(),
                to: version.to_string(),
            };
            if let (Some(folder), Ok(text)) = (marker.parent(), serde_json::to_string(&installed)) {
                let _ = fs::create_dir_all(folder).and_then(|()| fs::write(marker, text));
            }
        }
        Ok(())
    }

    fn restart(&self) {
        let (Kind::AppImage(image), Some(found)) = (&self.kind, &self.found) else {
            return;
        };
        match relaunch(image) {
            Ok(()) => self.set(Phase::Restarting, |_| {}),
            Err(error) => self.fail(
                Stage::Install,
                // i18n: {0} is a version number, {1} what the system said went wrong
                trf(
                    "Coldplate {0} is installed, but it could not be started: {1}. Close Coldplate and start \
                     it again.",
                    &[&found.version, &error],
                ),
            ),
        }
    }
}

fn relaunch(image: &Path) -> io::Result<()> {
    let mut command = Command::new("sh");
    command
        .args([
            "-c",
            "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$0\"",
        ])
        .arg(image)
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    switch::outside(&mut command);
    command.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_release_signed_with_the_key_for_its_own_version_is_installed() {
        const SUMS: &[u8] = include_bytes!("update/signed/Coldplate-0.8.0-SHA256SUMS");
        const SIGNATURE: &str = include_str!("update/signed/Coldplate-0.8.0-SHA256SUMS.minisig");
        let released = Version::new(0, 8, 0);
        assert_eq!(signed_for(SUMS, SIGNATURE, &released), Ok(()));
        assert!(signed_for(SUMS, SIGNATURE, &Version::new(0, 9, 0)).is_err());
        let mut forged = SUMS.to_vec();
        forged[0] ^= 1;
        assert!(signed_for(&forged, SIGNATURE, &released).is_err());
    }
}
