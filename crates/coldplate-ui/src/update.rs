use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_ipc::folders::Folders;
use coldplate_ipc::i18n::{tr, trf};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};

mod bundle;

const RELEASES: &str = "https://api.github.com/repos/sknowledge1/Coldplate/releases?per_page=20";
const RELEASE_KEY: &str = include_str!("../../../packaging/release-key.pub");
const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);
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
            Phase::Available => return open(&status.page),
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

fn from_store() -> bool {
    std::env::var_os("FLATPAK_ID").is_some() && !GITHUB_BUNDLE
}

pub fn off_reason() -> Option<String> {
    if from_store() {
        return Some(tr(
            "New versions of Coldplate come through the software centre it was installed from, \
             together with your other applications.",
        ));
    }
    if std::env::var_os(SWITCH_OFF).is_some() {
        // i18n: {0} is the name of an environment variable
        return Some(trf(
            "Looking for new versions is turned off by {0}.",
            &[&SWITCH_OFF],
        ));
    }
    if kind().is_none() {
        return Some(tr(
            "Coldplate looks for new versions only as an AppImage or a Flatpak. Update this installation \
             the way it was installed.",
        ));
    }
    None
}

fn kind() -> Option<Kind> {
    if std::env::var_os("FLATPAK_ID").is_some() {
        return GITHUB_BUNDLE.then_some(Kind::Flatpak);
    }
    let mounted = std::env::var_os("APPDIR")?;
    let image = std::env::var_os("APPIMAGE")?;
    std::env::current_exe()
        .ok()?
        .starts_with(mounted)
        .then(|| Kind::AppImage(PathBuf::from(image)))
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
    let worker = Worker {
        automatic: Arc::clone(&updater.automatic),
        kind,
        own: Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or_else(|_| Version::new(0, 0, 0)),
        status,
        report: Box::new(report),
        found: None,
        marker: folders
            .filter(|_| appimage)
            .map(|folders| folders.state.with_file_name(MARKER)),
        api: agent(Duration::from_secs(30)),
        files: agent(Duration::from_secs(30 * 60)),
    };
    let _ = thread::Builder::new()
        .name("update".into())
        .spawn(move || worker.run(&received));
    updater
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

#[derive(Serialize, Deserialize)]
struct Installed {
    from: String,
    to: String,
}

struct Worker {
    kind: Kind,
    automatic: Arc<AtomicBool>,
    own: Version,
    status: Arc<Mutex<Status>>,
    report: Box<dyn Fn(Status) + Send>,
    found: Option<Found>,
    marker: Option<PathBuf>,
    api: ureq::Agent,
    files: ureq::Agent,
}

impl Worker {
    fn run(mut self, orders: &Receiver<Order>) {
        let failed = self.after_install();
        if !failed {
            self.set(Phase::Idle, |_| {});
        }
        let mut next = self.automatic.load(Ordering::Relaxed).then(|| {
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
            self.fail(
                Stage::Install,
                // i18n: {0} and {1} are version numbers
                trf(
                    "The update to Coldplate {0} did not take effect: this is still {1}.",
                    &[&installed.to, &self.own],
                ),
            );
            return true;
        }
        false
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
                let automatic = can_install && self.automatic.load(Ordering::Relaxed);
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
        let _ = fs::remove_file(&part);
        match self.fetch(&found.version, url, *size, sums_url, signature_url, &part) {
            Err(problem) => self.fail(Stage::Download, problem),
            Ok(()) if automatic && !self.automatic.load(Ordering::Relaxed) => {
                self.set(Phase::Available, |_| {});
            }
            Ok(()) => {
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
    ) -> Result<(), String> {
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
        let mut digest = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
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
        file.sync_all().map_err(|error| error.to_string())
    }

    fn install(&self, version: &Version, part: &Path) -> Result<(), String> {
        let Kind::AppImage(image) = &self.kind else {
            return bundle::install(part);
        };
        fs::rename(part, image).map_err(|error| {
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

fn relaunch(image: &Path) -> std::io::Result<()> {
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
    if let Some(mounted) = std::env::var_os("APPDIR") {
        let mounted = PathBuf::from(mounted);
        let paths = std::env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
        let kept: Vec<PathBuf> = std::env::split_paths(&paths)
            .filter(|path| !path.as_os_str().is_empty() && !path.starts_with(&mounted))
            .collect();
        match std::env::join_paths(kept) {
            Ok(paths) if !paths.is_empty() => command.env("LD_LIBRARY_PATH", paths),
            _ => command.env_remove("LD_LIBRARY_PATH"),
        };
    }
    command.spawn().map(|_| ())
}

pub fn show(window: &crate::AppWindow, status: &Status) {
    use slint::ComponentHandle as _;

    let updates = window.global::<crate::Updates>();
    let version = &status.version;
    let own = env!("CARGO_PKG_VERSION");
    let (detail, action, enabled) = match status.phase {
        Phase::Off => (off_reason().unwrap_or_default(), String::new(), false),
        Phase::Idle => (
            if updates.get_automatic() {
                tr(
                    "Coldplate checks GitHub at startup and every four hours. Updates take effect the next time you start Coldplate.",
                )
            } else {
                tr("Coldplate looks for a new version only when you ask.")
            },
            tr("Check for Updates"),
            true,
        ),
        Phase::Checking => (tr("Looking for a new version…"), tr("Checking…"), false),
        Phase::UpToDate => (
            // i18n: {0} is a version number
            trf("Coldplate {0} is the newest version.", &[&own]),
            tr("Check for Updates"),
            true,
        ),
        Phase::Available if status.can_install => (
            // i18n: {0} is a version number
            trf("Coldplate {0} is available.", &[version]),
            tr("Install Update"),
            true,
        ),
        Phase::Available => (
            // i18n: {0} is a version number; keep "Coldplate-{0}.flatpak" as it is, it names a file
            trf(
                "Coldplate {0} is available. Install Coldplate-{0}.flatpak from its release page.",
                &[version],
            ),
            tr("Open the Release Page"),
            true,
        ),
        Phase::Downloading => (
            // i18n: {0} is a version number, {1} how much of it is downloaded, in per cent
            trf(
                "Downloading Coldplate {0}: {1} %",
                &[version, &status.percent],
            ),
            tr("Downloading…"),
            false,
        ),
        Phase::Installing => (tr("Installing the update…"), String::new(), false),
        Phase::Installed => (
            // i18n: {0} is a version number
            trf(
                "Coldplate {0} is installed. It will start next time you open Coldplate.",
                &[version],
            ),
            if status.can_restart {
                tr("Restart Now")
            } else {
                String::new()
            },
            status.can_restart,
        ),
        Phase::Restarting => (tr("Restarting…"), String::new(), false),
        Phase::Failed => (
            match status.failed_at {
                // i18n: {0} is what went wrong
                Stage::Check => trf("Could not look for a new version: {0}", &[&status.problem]),
                // i18n: {0} is a version number, {1} what went wrong
                Stage::Download => trf(
                    "Could not download Coldplate {0}: {1}",
                    &[version, &status.problem],
                ),
                Stage::Install => status.problem.clone(),
            },
            // i18n: a button: do again what did not work
            tr("Try Again"),
            true,
        ),
    };
    let pill = match status.phase {
        // i18n: a button in the navigation; {0} is the version Coldplate can be updated to
        Phase::Available if status.can_install => trf("Update to {0}", &[version]),
        // i18n: a button in the navigation; {0} is a version number
        Phase::Available => trf("Coldplate {0} Is Out", &[version]),
        // i18n: a button in the navigation; {0} is how much of the update is downloaded, in per cent
        Phase::Downloading => trf("Downloading {0} %", &[&status.percent]),
        _ => String::new(),
    };
    updates.set_shown(true);
    updates.set_from_store(status.phase == Phase::Off && from_store());
    updates.set_can_switch(status.phase != Phase::Off);
    updates.set_detail(detail.into());
    updates.set_action(action.into());
    updates.set_action_enabled(enabled);
    updates.set_pill(pill.into());
    updates.set_has_page(
        !status.page.is_empty()
            && matches!(
                status.phase,
                Phase::Available
                    | Phase::Downloading
                    | Phase::Installing
                    | Phase::Installed
                    | Phase::Failed
            ),
    );
    if status.phase == Phase::Restarting {
        let _ = slint::quit_event_loop();
    }
}

pub fn open(page: &str) {
    open_or(page, || {});
}

pub fn open_or(page: &str, failed: impl FnOnce() + Send + 'static) {
    let page = page.to_owned();
    thread::spawn(move || {
        let opened = Command::new("xdg-open")
            .arg(&page)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !opened {
            eprintln!("coldplate: cannot open {page}");
            failed();
        }
    });
}
