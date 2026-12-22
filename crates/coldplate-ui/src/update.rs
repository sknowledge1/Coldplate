use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_ipc::folders::Folders;
use coldplate_ipc::i18n::{tr, trf};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};

const RELEASES: &str = "https://api.github.com/repos/sknowledge1/Coldplate/releases?per_page=20";
const RELEASE_KEY: &str = include_str!("../../../packaging/release-key.pub");
const FIRST_CHECK: Duration = Duration::from_secs(15);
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
    Downloaded,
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
    pub replaces_itself: bool,
}

pub enum Acted {
    Nothing,
    Ask,
    Open(String),
}

#[derive(Clone)]
enum Kind {
    AppImage(PathBuf),
    Flatpak,
}

enum Order {
    Check,
    Download,
    Install,
    Automatic(bool),
}

pub struct Updater {
    orders: Sender<Order>,
    status: Arc<Mutex<Status>>,
}

impl Updater {
    pub fn status(&self) -> Status {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn act(&self) -> Acted {
        let status = self.status();
        let order = match (status.phase, status.failed_at) {
            (Phase::Idle | Phase::UpToDate, _) | (Phase::Failed, Stage::Check | Stage::Install) => {
                Order::Check
            }
            (Phase::Available, _) if !status.replaces_itself => return Acted::Open(status.page),
            (Phase::Available, _) | (Phase::Failed, Stage::Download) => Order::Download,
            (Phase::Downloaded, _) => return Acted::Ask,
            _ => return Acted::Nothing,
        };
        let _ = self.orders.send(order);
        Acted::Nothing
    }

    pub fn install(&self) {
        let _ = self.orders.send(Order::Install);
    }

    pub fn set_automatic(&self, on: bool) {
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
        status: Arc::clone(&status),
    };
    if off_reason().is_some() {
        report(Status::default());
        return updater;
    }
    let Some(kind) = kind() else {
        return updater;
    };
    let replaces_itself = matches!(kind, Kind::AppImage(_));
    let worker = Worker {
        replaces_itself,
        kind,
        own: Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or_else(|_| Version::new(0, 0, 0)),
        status,
        report: Box::new(report),
        found: None,
        ready: None,
        marker: folders
            .filter(|_| replaces_itself)
            .map(|folders| folders.state.with_file_name(MARKER)),
        api: agent(Duration::from_secs(30)),
        files: agent(Duration::from_secs(30 * 60)),
    };
    let _ = thread::Builder::new()
        .name("update".into())
        .spawn(move || worker.run(&received, automatic));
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

#[derive(Clone)]
struct Found {
    version: Version,
    page: String,
    image: Option<(String, u64)>,
    sums: Option<String>,
    signature: Option<String>,
}

fn image_asset(version: &Version) -> String {
    format!("Coldplate-{version}-x86_64.AppImage")
}

fn sums_asset(version: &Version) -> String {
    format!("Coldplate-{version}-SHA256SUMS")
}

fn signature_asset(version: &Version) -> String {
    format!("{}.minisig", sums_asset(version))
}

fn newest(releases: Vec<Release>, own: &Version, needs_image: bool) -> Option<Found> {
    releases
        .into_iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.trim_start_matches('v')).ok()?;
            let asset = |name: &str| release.assets.iter().find(|asset| asset.name == name);
            let image = asset(&image_asset(&version))
                .map(|asset| (asset.browser_download_url.clone(), asset.size));
            let sums = asset(&sums_asset(&version)).map(|asset| asset.browser_download_url.clone());
            let signature =
                asset(&signature_asset(&version)).map(|asset| asset.browser_download_url.clone());
            if needs_image && (image.is_none() || sums.is_none()) {
                return None;
            }
            Some(Found {
                version,
                page: release.html_url,
                image,
                sums,
                signature,
            })
        })
        .filter(|found| found.version > *own)
        .max_by(|a, b| a.version.cmp(&b.version))
}

fn expected_sum(sums: &str, version: &Version) -> Option<String> {
    let image = image_asset(version);
    sums.lines().find_map(|line| {
        let (sum, name) = line.split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == image).then(|| sum.to_ascii_lowercase())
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
    replaces_itself: bool,
    own: Version,
    status: Arc<Mutex<Status>>,
    report: Box<dyn Fn(Status) + Send>,
    found: Option<Found>,
    ready: Option<(Version, PathBuf)>,
    marker: Option<PathBuf>,
    api: ureq::Agent,
    files: ureq::Agent,
}

impl Worker {
    fn run(mut self, orders: &Receiver<Order>, automatic: bool) {
        self.tidy();
        if !self.after_install() {
            self.set(Phase::Idle, |_| {});
        }
        let mut next = automatic.then(|| Instant::now() + FIRST_CHECK);
        loop {
            let order = match next {
                Some(at) => match orders.recv_timeout(at.saturating_duration_since(Instant::now()))
                {
                    Ok(order) => order,
                    Err(RecvTimeoutError::Timeout) => {
                        next = Some(Instant::now() + CHECK_EVERY);
                        let phase = self.phase();
                        if !matches!(phase, Phase::Downloading | Phase::Downloaded) {
                            self.check();
                        }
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
                Order::Download => self.download(),
                Order::Install => self.install(),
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
            status.replaces_itself = self.replaces_itself;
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

    fn partial_files(&self) -> Option<(PathBuf, PathBuf, PathBuf)> {
        let Kind::AppImage(image) = &self.kind else {
            return None;
        };
        let folder = image.parent()?;
        let name = image.file_name()?.to_string_lossy();
        Some((
            image.clone(),
            folder.join(format!(".{name}.download")),
            folder.join(format!(".{name}.new")),
        ))
    }

    fn tidy(&self) {
        if let Some((_, part, new)) = self.partial_files() {
            let _ = fs::remove_file(part);
            let _ = fs::remove_file(new);
        }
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
        Ok(newest(releases, &self.own, self.replaces_itself))
    }

    fn check(&mut self) {
        self.set(Phase::Checking, |status| status.problem.clear());
        match self.look() {
            Err(problem) => match &self.ready {
                Some(_) => self.set(Phase::Downloaded, |_| {}),
                None => self.fail(Stage::Check, problem),
            },
            Ok(None) => self.set(Phase::UpToDate, |_| {}),
            Ok(Some(found)) => {
                let ready = self
                    .ready
                    .as_ref()
                    .is_some_and(|(version, _)| *version == found.version);
                let (version, page) = (found.version.to_string(), found.page.clone());
                self.found = Some(found);
                self.set(
                    if ready {
                        Phase::Downloaded
                    } else {
                        Phase::Available
                    },
                    |status| {
                        status.version = version;
                        status.page = page;
                    },
                );
            }
        }
    }

    fn download(&mut self) {
        let Some(found) = self.found.clone() else {
            return;
        };
        let (Some((image_url, size)), Some(sums_url), Some((_, part, new))) = (
            found.image.clone(),
            found.sums.clone(),
            self.partial_files(),
        ) else {
            return;
        };
        let version = found.version.to_string();
        self.set(Phase::Downloading, |status| {
            status.version = version.clone();
            status.percent = 0;
        });
        let Some(signature_url) = found.signature.clone() else {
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
        match self.fetch(
            &found.version,
            &image_url,
            size,
            &sums_url,
            &signature_url,
            &part,
        ) {
            Ok(()) => match fs::rename(&part, &new) {
                Ok(()) => {
                    self.ready = Some((found.version, new));
                    self.set(Phase::Downloaded, |_| {});
                }
                Err(error) => {
                    let _ = fs::remove_file(&part);
                    self.fail(Stage::Download, error.to_string());
                }
            },
            Err(problem) => {
                let _ = fs::remove_file(&part);
                self.fail(Stage::Download, problem);
            }
        }
    }

    fn fetch(
        &self,
        version: &Version,
        image_url: &str,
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
        let expected = expected_sum(&String::from_utf8_lossy(&sums), version).ok_or_else(|| {
            // i18n: {0} and {1} are file names
            trf(
                "{0} does not list {1}.",
                &[&sums_asset(version), &image_asset(version)],
            )
        })?;
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o755)
            .open(part)
            .map_err(|error| {
                // i18n: {0} is a folder, {1} what the system said went wrong
                trf(
                    "Coldplate cannot write into the folder the AppImage is in, {0}: {1}",
                    &[&part.parent().unwrap_or(part).display(), &error],
                )
            })?;
        let response = self
            .files
            .get(image_url)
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
        file.sync_all().map_err(|error| error.to_string())?;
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
        Ok(())
    }

    fn install(&mut self) {
        let Some(image) = self.partial_files().map(|(image, _, _)| image) else {
            return;
        };
        if let Ok(Some(found)) = self.look()
            && self
                .ready
                .as_ref()
                .is_none_or(|(version, _)| found.version > *version)
        {
            self.found = Some(found);
            self.download();
        }
        let Some((version, new)) = self.ready.clone() else {
            return;
        };
        if !new.exists() {
            self.ready = None;
            self.download();
            if self.ready.is_none() {
                return;
            }
        }
        if let Some(marker) = &self.marker {
            let installed = Installed {
                from: self.own.to_string(),
                to: version.to_string(),
            };
            if let (Some(folder), Ok(text)) = (marker.parent(), serde_json::to_string(&installed)) {
                let _ = fs::create_dir_all(folder).and_then(|()| fs::write(marker, text));
            }
        }
        if let Err(error) = fs::rename(&new, &image) {
            if let Some(marker) = &self.marker {
                let _ = fs::remove_file(marker);
            }
            self.fail(
                Stage::Install,
                // i18n: {0} is a file, {1} what the system said went wrong
                trf("Cannot replace {0}: {1}", &[&image.display(), &error]),
            );
            return;
        }
        self.ready = None;
        match relaunch(&image) {
            Ok(()) => self.set(Phase::Restarting, |_| {}),
            Err(error) => self.fail(
                Stage::Install,
                // i18n: {0} is a version number, {1} what the system said went wrong
                trf(
                    "Coldplate {0} is installed, but it could not be started: {1}. Close Coldplate and start \
                     it again.",
                    &[&version, &error],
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

thread_local! {
    static SHOWN: std::cell::Cell<Phase> = const { std::cell::Cell::new(Phase::Off) };
}

pub fn show(window: &crate::AppWindow, status: &Status) {
    use slint::ComponentHandle as _;

    let updates = window.global::<crate::Updates>();
    let before = SHOWN.with(|shown| shown.replace(status.phase));
    let version = &status.version;
    let own = env!("CARGO_PKG_VERSION");
    let (detail, action, enabled) = match status.phase {
        Phase::Off => (off_reason().unwrap_or_default(), String::new(), false),
        Phase::Idle => (
            if updates.get_automatic() {
                tr(
                    "Coldplate looks for a new version on GitHub a little after it starts and then every \
                     four hours.",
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
        Phase::Available if status.replaces_itself => (
            // i18n: {0} is a version number
            trf("Coldplate {0} is available.", &[version]),
            // i18n: a button: download the new version of Coldplate
            tr("Download"),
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
        Phase::Downloaded => (
            // i18n: {0} is a version number
            trf(
                "Coldplate {0} is downloaded. Restart Coldplate to install it.",
                &[version],
            ),
            tr("Restart and Install"),
            true,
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
        Phase::Available if status.replaces_itself => trf("Update to {0}", &[version]),
        // i18n: a button in the navigation; {0} is a version number
        Phase::Available => trf("Coldplate {0} Is Out", &[version]),
        // i18n: a button in the navigation; {0} is how much of the update is downloaded, in per cent
        Phase::Downloading => trf("Downloading {0} %", &[&status.percent]),
        Phase::Downloaded => tr("Restart to Update"),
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
                Phase::Available | Phase::Downloading | Phase::Downloaded
            ),
    );
    updates.set_question(
        // i18n: {0} is a version number
        trf(
            "Install Coldplate {0} and restart? The window closes and opens again, and the Coldplate \
             service restarts with it.",
            &[version],
        )
        .into(),
    );
    if status.phase == Phase::Downloaded && before == Phase::Downloading {
        updates.set_toast(
            // i18n: {0} is a version number
            trf(
                "Coldplate {0} is ready. Restart Coldplate to install it, now or whenever suits you.",
                &[version],
            )
            .into(),
        );
    } else if status.phase != Phase::Downloaded {
        updates.set_toast("".into());
    }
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
