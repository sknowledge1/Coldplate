use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::APP_ID;
use crate::i18n::{tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    AppImage,
    Flatpak,
}

impl Kind {
    pub fn own() -> Option<Self> {
        if env::var_os("FLATPAK_ID").is_some() {
            return Some(Self::Flatpak);
        }
        let mounted = mount()?;
        env::var_os("APPIMAGE")?;
        (off_mount() || env::current_exe().ok()?.starts_with(mounted)).then_some(Self::AppImage)
    }

    pub fn other(self) -> Self {
        match self {
            Self::AppImage => Self::Flatpak,
            Self::Flatpak => Self::AppImage,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::AppImage => "AppImage",
            Self::Flatpak => "Flatpak",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::AppImage => "appimage",
            Self::Flatpak => "flatpak",
        }
    }
}

const OFF_MOUNT: &str = "COLDPLATE_OFF_MOUNT";
const FOLDER: &str = "APPDIR";
const LIBRARIES: &str = "LD_LIBRARY_PATH";

struct Mount {
    folder: OsString,
    libraries: Option<OsString>,
}

static MOUNT: OnceLock<Mount> = OnceLock::new();

pub fn mount() -> Option<PathBuf> {
    MOUNT
        .get()
        .map(|mount| mount.folder.clone())
        .or_else(|| env::var_os(FOLDER))
        .map(PathBuf::from)
}

pub fn environment_for_others() -> Vec<(&'static str, Option<OsString>)> {
    let Some(folder) = env::var_os(FOLDER).filter(|folder| !folder.is_empty()) else {
        return Vec::new();
    };
    let real = fs::canonicalize(&folder).unwrap_or_else(|_| PathBuf::from(&folder));
    if !off_mount() && !env::current_exe().is_ok_and(|program| program.starts_with(&real)) {
        return Vec::new();
    }
    let libraries = env::var_os(LIBRARIES);
    let others = env::split_paths(libraries.as_deref().unwrap_or_default()).filter(|path| {
        !path.as_os_str().is_empty() && !path.starts_with(&real) && !path.starts_with(&folder)
    });
    let others = env::join_paths(others)
        .ok()
        .filter(|others| !others.is_empty());
    let _ = MOUNT.set(Mount { folder, libraries });
    vec![(FOLDER, None), (LIBRARIES, others)]
}

pub fn own_program(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    if let Some(mount) = MOUNT.get() {
        command.env(FOLDER, &mount.folder);
        if let Some(libraries) = &mount.libraries {
            command.env(LIBRARIES, libraries);
        }
    }
    command
}

pub fn outside(command: &mut Command) -> &mut Command {
    for (name, value) in environment_for_others() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    for name in ["APPIMAGE", "ARGV0", "OWD", OFF_MOUNT] {
        command.env_remove(name);
    }
    command
}

fn off_mount() -> bool {
    env::var(OFF_MOUNT).is_ok_and(|pid| pid == std::process::id().to_string())
}

fn forget(copy: &Path) {
    let _ = fs::remove_file(copy);
    if let Some(folder) = copy.parent() {
        let _ = fs::remove_dir(folder);
    }
}

pub fn leave_mount(let_go: impl FnOnce()) {
    use std::os::unix::process::CommandExt as _;

    if off_mount() {
        if let Ok(copy) = env::current_exe() {
            forget(&copy);
        }
        return;
    }
    if Kind::own() != Some(Kind::AppImage) {
        return;
    }
    let mut words = env::args_os();
    let name = words.next().unwrap_or_else(|| "coldplated".into());
    let moved = || -> io::Result<io::Error> {
        let pid = std::process::id();
        let folder = crate::folders::runtime()
            .map(|runtime| runtime.join(format!("coldplate/off-mount-{pid}")))
            .ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set or not absolute"))?;
        fs::create_dir_all(&folder)?;
        let copy = folder.join("coldplated");
        let error = match fs::copy(env::current_exe()?, &copy) {
            Ok(_) => {
                let mut command = Command::new(&copy);
                command
                    .arg0(&name)
                    .args(words)
                    .envs(mount().map(|folder| (FOLDER, folder)))
                    .env(OFF_MOUNT, pid.to_string());
                let_go();
                command.exec()
            }
            Err(error) => error,
        };
        forget(&copy);
        Ok(error)
    };
    let error = moved().unwrap_or_else(|error| error);
    eprintln!(
        "coldplated: runs from the AppImage's mount, so a stop may end it before it has finished: {error}"
    );
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub seen: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appimage: Option<Record>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flatpak: Option<Record>,
}

impl Shared {
    pub fn record(&self, kind: Kind) -> Option<&Record> {
        match kind {
            Kind::AppImage => self.appimage.as_ref(),
            Kind::Flatpak => self.flatpak.as_ref(),
        }
    }

    fn record_mut(&mut self, kind: Kind) -> &mut Option<Record> {
        match kind {
            Kind::AppImage => &mut self.appimage,
            Kind::Flatpak => &mut self.flatpak,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Alone,
    Undecided,
    Chosen,
    NotChosen,
}

impl Standing {
    pub fn of(own: Kind, other_present: bool, chosen: Option<Kind>) -> Self {
        match chosen {
            _ if !other_present => Self::Alone,
            None => Self::Undecided,
            Some(kind) if kind == own => Self::Chosen,
            Some(_) => Self::NotChosen,
        }
    }

    pub fn may_drive(self) -> bool {
        self != Self::NotChosen
    }

    pub fn may_take(self) -> bool {
        matches!(self, Self::Alone | Self::Chosen)
    }
}

#[derive(Debug, Clone)]
pub struct Look {
    pub own: Kind,
    pub other_present: bool,
    pub shared: Shared,
    file: PathBuf,
}

const SEEN_AGAIN: u64 = 24 * 60 * 60;

impl Look {
    pub fn read() -> Option<Self> {
        let own = Kind::own()?;
        let file = shared_file()?;
        let shared = load(&file);
        let other_present = match own {
            Kind::AppImage => flatpak_installed(),
            Kind::Flatpak => shared.appimage.is_some(),
        };
        Some(Self {
            own,
            other_present,
            shared,
            file,
        })
    }

    pub fn now() -> Option<Self> {
        let mut look = Self::read()?;
        let recorded = match look.own {
            Kind::AppImage => look.other_present,
            Kind::Flatpak => look.file.exists(),
        };
        if recorded {
            let me = own_record(look.own);
            let known = look.shared.record(look.own);
            let fresh = known.is_some_and(|known| {
                known.version == me.version
                    && known.path == me.path
                    && me.seen.saturating_sub(known.seen) < SEEN_AGAIN
            });
            if !fresh {
                *look.shared.record_mut(look.own) = Some(me);
                if let Err(error) = store(&look.file, &look.shared) {
                    eprintln!("coldplate: cannot write {}: {error}", look.file.display());
                }
            }
        }
        Some(look)
    }

    pub fn standing(&self) -> Standing {
        Standing::of(self.own, self.other_present, self.shared.chosen)
    }

    pub fn other_record(&self) -> Option<&Record> {
        self.shared.record(self.own.other())
    }

    pub fn choose(&mut self, kind: Kind) -> io::Result<()> {
        let mut shared = load(&self.file);
        shared.chosen = Some(kind);
        *shared.record_mut(self.own) = Some(own_record(self.own));
        store(&self.file, &shared)?;
        self.shared = shared;
        Ok(())
    }
}

pub fn may_take() -> bool {
    Look::read().is_none_or(|look| look.standing().may_take())
}

pub fn shared_file() -> Option<PathBuf> {
    Some(
        PathBuf::from(env::var_os("HOME")?)
            .join(".var/app")
            .join(APP_ID)
            .join("config/coldplate/package.toml"),
    )
}

fn flatpak_installed() -> bool {
    let home = env::var_os("HOME").map(PathBuf::from);
    let user = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(home?.join(".local/share")))
        .map(|data| data.join("flatpak"));
    user.into_iter()
        .chain([PathBuf::from("/var/lib/flatpak")])
        .any(|base| {
            base.join("app")
                .join(APP_ID)
                .join("current/active")
                .exists()
        })
}

fn own_record(kind: Kind) -> Record {
    Record {
        version: env!("CARGO_PKG_VERSION").to_string(),
        path: match kind {
            Kind::AppImage => env::var_os("APPIMAGE").map(PathBuf::from),
            Kind::Flatpak => None,
        },
        seen: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
    }
}

fn load(file: &Path) -> Shared {
    fs::read_to_string(file)
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default()
}

fn store(file: &Path, shared: &Shared) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let text = toml::to_string(shared).map_err(io::Error::other)?;
    let partial = file.with_extension(format!("toml.{}", std::process::id()));
    fs::write(&partial, text)?;
    fs::rename(&partial, file)
}

pub struct Watch {
    file: Option<PathBuf>,
    stamp: Option<(SystemTime, u64)>,
}

impl Watch {
    pub fn new() -> Self {
        let file = shared_file();
        let stamp = file.as_deref().and_then(stamp);
        Self { file, stamp }
    }

    pub fn changed(&mut self) -> bool {
        let now = self.file.as_deref().and_then(stamp);
        now != std::mem::replace(&mut self.stamp, now)
    }
}

impl Default for Watch {
    fn default() -> Self {
        Self::new()
    }
}

fn stamp(file: &Path) -> Option<(SystemTime, u64)> {
    let metadata = fs::metadata(file).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

pub fn not_chosen(look: &Look) -> String {
    // i18n: {0} is the kind of installation chosen, {1} this one: "AppImage" or "Flatpak"
    trf(
        "Coldplate is set to use the {0}, so the service of this {1} does not start.",
        &[&look.own.other().name(), &look.own.name()],
    )
}

pub fn folder_closed(folder: &Path) -> String {
    // i18n: why the OCTO cannot be used, after "No OCTO can be used right now:"; {0} is a folder
    trf(
        "this Flatpak may no longer reach the settings folder {0}",
        &[&folder.display()],
    )
}

pub fn folder_missing(folder: &Path) -> String {
    // i18n: why the OCTO cannot be used, after "No OCTO can be used right now:"; {0} is a folder
    trf(
        "the settings folder {0} is missing, and Coldplate waits for it",
        &[&folder.display()],
    )
}

pub fn from_another_computer() -> String {
    // i18n: why the OCTO cannot be used, after "No OCTO can be used right now:"
    tr(
        "the settings were last used on another computer, and Coldplate waits to be told to use them here",
    )
}

pub fn settings_held() -> String {
    match Look::read() {
        // i18n: why the OCTO cannot be used, after "No OCTO can be used right now:"; {0} is "AppImage" or "Flatpak"
        Some(look) if look.other_present => trf(
            "Coldplate is already running as the {0}",
            &[&look.own.other().name()],
        ),
        // i18n: why the OCTO cannot be used, after "No OCTO can be used right now:"
        _ => tr("another Coldplate service is using the same settings"),
    }
}

pub fn held_elsewhere(by_coldplate: bool) -> String {
    match Look::read() {
        // i18n: why the OCTO cannot be used, after "No OCTO can be used right now:"; {0} is "AppImage" or "Flatpak"
        Some(look) if look.other_present => trf(
            "Coldplate is already running as the {0}",
            &[&look.own.other().name()],
        ),
        // i18n: why the OCTO cannot be used, after "No OCTO can be used right now:"
        _ if by_coldplate => tr("another Coldplate service is using the OCTO"),
        // i18n: why the OCTO cannot be used, after "No OCTO can be used right now:"
        _ => tr("another Coldplate service or another program is using the OCTO"),
    }
}
