use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::folders::{Folders, Note, Place};
use crate::i18n::trf;

const SETTINGS: [&str; 7] = [
    "engine.toml",
    "automation.json",
    "accounts.json",
    "pages.json",
    "charts.json",
    "ui.json",
    "machine",
];
const COUNT_AS_SETTINGS: usize = 5;
const NEWER: &str = "newer-settings";
const EVENTS: [&str; 3] = ["events.log", "events-outputs.log", "events-window.log"];
const BACK: &str = "bring-back";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    Nothing,
    Moved { files: usize },
    Kept { folder: PathBuf, files: usize },
}

pub trait Service {
    fn answers(&self) -> bool;
    fn stop_if_from_before(&self) -> Option<bool>;
    fn stop(&self) -> bool;
}

#[derive(Debug, Default)]
pub struct Start {
    pub folders: Option<Folders>,
    pub missing: Option<PathBuf>,
    pub failed: Option<(PathBuf, io::Error)>,
    pub told: Option<String>,
    pub in_the_way: bool,
}

pub fn told(taken: &Taken, shared: &Folders) -> Option<String> {
    match taken {
        Taken::Nothing => None,
        // i18n: a line of the event log; {0} is a folder
        Taken::Moved { .. } => Some(trf(
            "Moved the settings, profiles and logs to {0}; the folders they were in hold none any more.",
            &[&shared.root.display()],
        )),
        // i18n: a line of the event log; {0} and {1} are folders
        Taken::Kept { folder, .. } => Some(trf(
            "The settings in {0} are used. The ones this installation had before were moved to {1}, unchanged.",
            &[&shared.root.display(), &folder.display()],
        )),
    }
}

const LOOK_AGAIN: Duration = Duration::from_millis(300);
const GONE_YET: Duration = Duration::from_millis(50);
const SERVICE_PATIENCE: Duration = Duration::from_secs(5);

pub fn back_file(folders: &Folders) -> PathBuf {
    folders.settings.join(BACK)
}

pub fn newer_folder(folders: &Folders) -> PathBuf {
    folders.settings.join(NEWER)
}

pub fn ask_back(folders: &Folders) -> io::Result<()> {
    fs::write(back_file(folders), "")
}

pub fn decline_back(folders: &Folders) -> io::Result<PathBuf> {
    let folder = folders.root.join("kept").join(format!("{}-newer", stamp()));
    fs::create_dir_all(&folder)?;
    let kept = folder.join(NEWER);
    fs::rename(newer_folder(folders), &kept)?;
    Ok(kept)
}

pub fn bring_back(folders: &Folders) -> io::Result<Option<PathBuf>> {
    let mark = back_file(folders);
    if !mark.exists() {
        return Ok(None);
    }
    let from = newer_folder(folders);
    if !from.is_dir() {
        fs::remove_file(&mark)?;
        return Ok(None);
    }
    let kept = folders.root.join("kept").join(format!("{}-older", stamp()));
    let mut names = Vec::new();
    for entry in fs::read_dir(&from)? {
        names.push(entry?.file_name());
    }
    let now: Vec<(PathBuf, PathBuf)> = names
        .iter()
        .map(|name| {
            (
                folders.settings.join(name),
                kept.join("settings").join(name),
            )
        })
        .collect();
    copy_all(&now, false)?;
    for name in &names {
        let mut arriving = name.clone();
        arriving.push(".arriving");
        let arriving = folders.settings.join(arriving);
        copy_tree(&from.join(name), &arriving, false)?;
        fs::rename(&arriving, folders.settings.join(name))?;
    }
    fs::remove_dir_all(&from)?;
    fs::remove_file(&mark)?;
    Ok(Some(kept))
}

pub fn told_back(kept: &Path) -> String {
    // i18n: a line of the event log; {0} is a folder
    trf(
        "Brought back the settings as a newer Coldplate left them. The ones used since are kept in {0}, unchanged.",
        &[&kept.display()],
    )
}

pub fn settle(kind: &str, patience: Duration, may_take: bool, service: &dyn Service) -> Start {
    let own = Folders::own().filter(|_| Folders::place() != Place::Named);
    let (Some(own), Some(shared)) = (own, Folders::shared()) else {
        return Start {
            folders: Folders::current(),
            ..Start::default()
        };
    };
    let until = Instant::now() + patience;
    let mut start = move_old(&own, &shared, kind, until, may_take, service);
    if start.missing.is_some() {
        return start;
    }
    start.folders = Folders::current();
    if let Some(folders) = start
        .folders
        .as_ref()
        .filter(|folders| back_file(folders).exists())
    {
        let mut asked = false;
        loop {
            match folders.hold() {
                Ok(Some(_held)) => {
                    match bring_back(folders) {
                        Ok(Some(kept)) => start.told = Some(told_back(&kept)),
                        Ok(None) => {}
                        Err(error) => start.failed = Some((newer_folder(folders), error)),
                    }
                    break;
                }
                Ok(None) if Instant::now() < until + patience => {
                    if !std::mem::replace(&mut asked, true) {
                        service.stop();
                    }
                    thread::sleep(LOOK_AGAIN);
                }
                _ => break,
            }
        }
    }
    start
}

fn move_old(
    own: &Folders,
    shared: &Folders,
    kind: &str,
    until: Instant,
    may_take: bool,
    service: &dyn Service,
) -> Start {
    let mut start = Start::default();
    let leave = until.min(Instant::now() + SERVICE_PATIENCE);
    let mut going = false;
    loop {
        let late = Instant::now() >= until;
        if shared.missing(own) {
            if late {
                start.missing = Some(shared.root.clone());
                break;
            }
        } else if !may_take || !has_old(own, shared) {
            break;
        } else if blocked(own, shared, service, &mut going) {
            if Instant::now() >= leave {
                start.in_the_way = true;
                break;
            }
        } else {
            match (shared.hold(), own.hold()) {
                (Ok(Some(_held)), Ok(Some(_old))) => {
                    match take(own, shared, kind).and_then(|taken| {
                        Note::write(own, shared)?;
                        Ok(taken)
                    }) {
                        Ok(taken) => start.told = told(&taken, shared),
                        Err(error) => start.failed = Some((shared.root.clone(), error)),
                    }
                    break;
                }
                (Ok(None), _) if !late => {}
                (Err(error), _) => {
                    start.failed = Some((shared.lock.clone(), error));
                    break;
                }
                _ => break,
            }
        }
        thread::sleep(if going { GONE_YET } else { LOOK_AGAIN });
    }
    start
}

fn blocked(own: &Folders, shared: &Folders, service: &dyn Service, going: &mut bool) -> bool {
    if shared.held() || own.held() || !service.answers() {
        return false;
    }
    if !*going {
        match service.stop_if_from_before() {
            Some(true) => *going = true,
            Some(false) => return false,
            None => {}
        }
    }
    true
}

pub fn in_the_way(may_take: bool, service: &dyn Service) -> bool {
    let own = Folders::own().filter(|_| Folders::place() != Place::Named);
    let (Some(own), Some(shared)) = (own, Folders::shared()) else {
        return false;
    };
    may_take
        && !shared.missing(&own)
        && has_old(&own, &shared)
        && blocked(&own, &shared, service, &mut false)
}

fn items(old: &Folders, new: &Folders) -> Vec<(PathBuf, PathBuf)> {
    let mut items: Vec<(PathBuf, PathBuf)> = SETTINGS
        .iter()
        .chain([&NEWER])
        .map(|name| (old.settings.join(name), new.settings.join(name)))
        .collect();
    items.extend(
        EVENTS
            .iter()
            .map(|name| (old.events.join(name), new.events.join(name))),
    );
    let pick: [fn(&Folders) -> &PathBuf; 9] = [
        |folders| &folders.profiles,
        |folders| &folders.baselines,
        |folders| &folders.found,
        |folders| &folders.before_write,
        |folders| &folders.logs,
        |folders| &folders.exports,
        |folders| &folders.screenshots,
        |folders| &folders.state,
        |folders| &folders.window,
    ];
    items.extend(
        pick.iter()
            .map(|pick| (pick(old).clone(), pick(new).clone())),
    );
    items
}

pub fn has_old(old: &Folders, new: &Folders) -> bool {
    old.settings != new.settings
        && items(old, new)
            .iter()
            .any(|(from, _)| from.symlink_metadata().is_ok())
}

pub fn has_settings(folders: &Folders) -> bool {
    SETTINGS[..COUNT_AS_SETTINGS]
        .iter()
        .any(|name| folders.settings.join(name).exists())
}

pub fn older_exports() -> Vec<PathBuf> {
    let under = |data: &str| {
        let data = PathBuf::from(std::env::var_os("HOME")?)
            .join(data)
            .join("coldplate");
        Some(Folders::apart(&data, &data, &data).exports)
    };
    [
        Folders::own().map(|own| own.exports),
        under(".local/share"),
        under(&format!(".var/app/{}/data", crate::APP_ID)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn within<'a>(file: &'a Path, folder: &Path) -> Option<&'a Path> {
    let rest = file.strip_prefix(folder).ok()?;
    let mut parts = rest.components().peekable();
    (parts.peek().is_some() && parts.all(|part| matches!(part, Component::Normal(_))))
        .then_some(rest)
}

pub fn brought_along(file: &Path, older: &[PathBuf], now: &Path) -> Option<PathBuf> {
    older.iter().find_map(|folder| {
        let rest = within(file, folder)?;
        (folder.as_path() != now && !folder.is_dir()).then(|| now.join(rest))
    })
}

pub fn take(old: &Folders, new: &Folders, kind: &str) -> io::Result<Taken> {
    if !has_old(old, new) {
        return Ok(Taken::Nothing);
    }
    let mark = new.taking_file();
    if has_settings(new) && !mark.exists() {
        let folder = new.root.join("kept").join(format!("{}-{kind}", stamp()));
        let kept = Folders::under(&folder);
        let files = copy_all(&items(old, &kept), false)?;
        for pick in [
            (|folders| &folders.baselines) as fn(&Folders) -> &PathBuf,
            |folders| &folders.found,
            |folders| &folders.before_write,
        ] {
            copy_all(&[(pick(old).clone(), pick(new).clone())], true)?;
        }
        remove_all(old, new)?;
        return Ok(Taken::Kept { folder, files });
    }
    fs::create_dir_all(&new.root)?;
    fs::write(&mark, format!("{kind}\n"))?;
    let files = copy_all(&items(old, new), false)?;
    remove_all(old, new)?;
    fs::remove_file(&mark)?;
    Ok(Taken::Moved { files })
}

fn stamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}-{:02}-{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn civil(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let of_era = shifted % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    (year_of_era + era * 400 + u64::from(month <= 2), month, day)
}

fn copy_all(items: &[(PathBuf, PathBuf)], keep_older: bool) -> io::Result<usize> {
    let mut files = 0;
    for (from, to) in items {
        files += copy_tree(from, to, keep_older)?;
    }
    Ok(files)
}

fn copy_tree(from: &Path, to: &Path, keep_older: bool) -> io::Result<usize> {
    let Ok(metadata) = from.metadata() else {
        return Ok(0);
    };
    if metadata.is_dir() {
        fs::create_dir_all(to)?;
        let mut files = 0;
        for entry in fs::read_dir(from)? {
            let name = entry?.file_name();
            files += copy_tree(&from.join(&name), &to.join(&name), keep_older)?;
        }
        return Ok(files);
    }
    if !metadata.is_file() {
        return Ok(0);
    }
    if keep_older
        && let (Ok(there), Ok(here)) = (to.metadata(), metadata.modified())
        && there.modified().is_ok_and(|there| there <= here)
    {
        return Ok(0);
    }
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::copy(from, to)?;
    let copy = File::options().write(true).open(to)?;
    if let Ok(modified) = metadata.modified() {
        copy.set_modified(modified)?;
    }
    copy.sync_all()?;
    if !same(from, to)? {
        return Err(io::Error::other(format!(
            "the copy {} differs from {}",
            to.display(),
            from.display()
        )));
    }
    Ok(1)
}

fn same(one: &Path, other: &Path) -> io::Result<bool> {
    let (mut one, mut other) = (File::open(one)?, File::open(other)?);
    if one.metadata()?.len() != other.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let read = one.read(&mut left)?;
        if read == 0 {
            return Ok(true);
        }
        other.read_exact(&mut right[..read])?;
        if left[..read] != right[..read] {
            return Ok(false);
        }
    }
}

fn remove_all(old: &Folders, new: &Folders) -> io::Result<()> {
    for (from, _) in items(old, new) {
        let Ok(metadata) = from.symlink_metadata() else {
            continue;
        };
        if metadata.is_dir() {
            fs::remove_dir_all(&from)?;
        } else {
            fs::remove_file(&from)?;
        }
    }
    if old.lock != new.lock {
        let _ = fs::remove_file(&old.lock);
    }
    for folder in [old.window.parent(), Some(old.root.as_path())] {
        if let Some(folder) = folder.filter(|folder| *folder != old.settings) {
            let _ = fs::remove_dir(folder);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const ENGINE: &str = "[pump_outputs.TEST0001]\nfan7 = true\nfan2 = false\n";

    fn folders(name: &str) -> (PathBuf, Folders, Folders) {
        let base = std::env::temp_dir().join(format!("coldplate-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let old = Folders::apart(
            &base.join("config"),
            &base.join("data"),
            &base.join("state"),
        );
        let new = Folders::under(&base.join("documents/Coldplate"));
        fs::create_dir_all(&old.settings).unwrap();
        fs::write(old.settings.join("engine.toml"), ENGINE).unwrap();
        fs::write(old.settings.join("package.toml"), "chosen = \"appimage\"\n").unwrap();
        fs::create_dir_all(old.profiles.join("TEST0001")).unwrap();
        fs::write(old.profiles.join("TEST0001/profile1.bin"), [3u8; 64]).unwrap();
        fs::create_dir_all(old.baselines.join("TEST0001/firmware-1021")).unwrap();
        fs::write(
            old.baselines.join("TEST0001/firmware-1021/feature-03.bin"),
            [1u8; 64],
        )
        .unwrap();
        fs::write(&old.state, "{}").unwrap();
        (base, old, new)
    }

    const LATER: &str = "[pump_outputs.TEST0001]\nfan7 = true\nfan2 = true\n";

    struct Before<'a> {
        old: &'a Folders,
        says: Option<bool>,
        deaf: Cell<u32>,
        stops: Cell<u32>,
        running: Cell<bool>,
    }

    impl<'a> Before<'a> {
        fn new(old: &'a Folders, says: Option<bool>, deaf: u32) -> Self {
            Self {
                old,
                says,
                deaf: Cell::new(deaf),
                stops: Cell::new(0),
                running: Cell::new(true),
            }
        }
    }

    impl Service for Before<'_> {
        fn answers(&self) -> bool {
            self.running.get()
        }

        fn stop_if_from_before(&self) -> Option<bool> {
            if self.says != Some(true) {
                return self.says;
            }
            self.stops.set(self.stops.get() + 1);
            if self.deaf.get() > 0 {
                self.deaf.set(self.deaf.get() - 1);
                return None;
            }
            fs::write(self.old.settings.join("engine.toml"), LATER).unwrap();
            fs::write(&self.old.state, "{\"stopped\":true}").unwrap();
            fs::write(self.old.events.join("events.log"), "The service stopped\n").unwrap();
            self.running.set(false);
            Some(true)
        }

        fn stop(&self) -> bool {
            unreachable!("only a service that holds the folder is asked to stop")
        }
    }

    #[test]
    fn pump_marks_are_moved_only_once_a_service_from_before_the_move_has_gone() {
        let (base, old, new) = folders("before");
        let service = Before::new(&old, Some(true), 1);
        let soon = Instant::now() + Duration::from_secs(30);
        let start = move_old(&old, &new, "appimage", soon, true, &service);
        assert!(start.failed.is_none() && start.missing.is_none() && !start.in_the_way);
        assert_eq!(service.stops.get(), 2);
        assert_eq!(start.told, told(&Taken::Moved { files: 5 }, &new));
        assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), LATER);
        assert_eq!(
            fs::read_to_string(&new.state).unwrap(),
            "{\"stopped\":true}"
        );
        assert!(new.events.join("events.log").exists());
        assert!(!has_old(&old, &new) && !new.root.join("kept").exists());
        fs::remove_dir_all(&base).unwrap();

        for (says, asked) in [(Some(true), true), (None, false)] {
            let (base, old, new) = folders("stays");
            let service = Before::new(&old, says, u32::MAX);
            let soon = Instant::now() + 3 * LOOK_AGAIN;
            let start = move_old(&old, &new, "appimage", soon, true, &service);
            assert_eq!(service.stops.get() > 0, asked);
            assert!(start.in_the_way && start.failed.is_none() && start.told.is_none());
            assert_eq!(
                fs::read_to_string(old.settings.join("engine.toml")).unwrap(),
                ENGINE
            );
            assert!(old.profiles.join("TEST0001/profile1.bin").exists());
            assert!(!new.root.exists() && !old.lock.exists());
            fs::remove_dir_all(&base).unwrap();
        }

        let (base, old, new) = folders("elsewhere");
        let service = Before::new(&old, Some(false), 0);
        let start = move_old(&old, &new, "appimage", soon, true, &service);
        assert_eq!(service.stops.get(), 0);
        assert_eq!(start.told, told(&Taken::Moved { files: 4 }, &new));
        assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), ENGINE);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pump_marks_arrive_byte_for_byte_and_the_old_set_goes_only_then() {
        let (base, old, new) = folders("take");
        assert_eq!(
            take(&old, &new, "appimage").unwrap(),
            Taken::Moved { files: 4 }
        );
        assert_eq!(
            fs::read_to_string(new.settings.join("engine.toml")).unwrap(),
            ENGINE
        );
        assert_eq!(
            fs::read(new.profiles.join("TEST0001/profile1.bin")).unwrap(),
            [3u8; 64]
        );
        assert!(!old.settings.join("engine.toml").exists());
        assert!(!old.profiles.exists());
        assert!(old.settings.join("package.toml").exists());
        assert!(!new.taking_file().exists());
        assert_eq!(take(&old, &new, "appimage").unwrap(), Taken::Nothing);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_copy_that_fails_leaves_the_old_set_whole_and_marks_the_folder() {
        let (base, old, new) = folders("fail");
        fs::create_dir_all(&new.root).unwrap();
        fs::write(&new.profiles, "in the way").unwrap();
        assert!(take(&old, &new, "appimage").is_err());
        assert_eq!(
            fs::read_to_string(old.settings.join("engine.toml")).unwrap(),
            ENGINE
        );
        assert!(old.profiles.join("TEST0001/profile1.bin").exists());
        assert!(old.state.exists());
        assert!(new.taking_file().exists());

        fs::remove_file(&new.profiles).unwrap();
        assert_eq!(
            take(&old, &new, "appimage").unwrap(),
            Taken::Moved { files: 4 }
        );
        assert!(!new.taking_file().exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pump_marks_brought_back_are_the_newer_ones_and_the_ones_in_between_are_kept() {
        let (base, _, new) = folders("back");
        let newer = "[pump_outputs.TEST0001]\nfan7 = true\nlater = 1\n";
        fs::create_dir_all(newer_folder(&new)).unwrap();
        fs::write(new.engine_file(), ENGINE).unwrap();
        fs::write(newer_folder(&new).join("engine.toml"), newer).unwrap();
        assert_eq!(bring_back(&new).unwrap(), None);
        assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), ENGINE);
        ask_back(&new).unwrap();
        let kept = bring_back(&new).unwrap().unwrap();
        assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), newer);
        assert_eq!(
            fs::read_to_string(kept.join("settings/engine.toml")).unwrap(),
            ENGINE
        );
        assert!(!newer_folder(&new).exists() && !back_file(&new).exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn settings_already_there_stay_and_the_old_set_is_kept_aside_whole() {
        let (base, old, new) = folders("kept");
        fs::create_dir_all(&new.settings).unwrap();
        let theirs = "[pump_outputs.TEST0001]\nfan3 = true\n";
        fs::write(new.settings.join("engine.toml"), theirs).unwrap();
        let Taken::Kept { folder, files } = take(&old, &new, "flatpak").unwrap() else {
            panic!("not kept");
        };
        assert_eq!(files, 4);
        assert_eq!(
            fs::read_to_string(new.settings.join("engine.toml")).unwrap(),
            theirs
        );
        assert_eq!(
            fs::read_to_string(folder.join("settings/engine.toml")).unwrap(),
            ENGINE
        );
        assert!(folder.join("profiles/TEST0001/profile1.bin").exists());
        assert!(!new.profiles.exists());
        assert!(
            new.baselines
                .join("TEST0001/firmware-1021/feature-03.bin")
                .exists()
        );
        assert!(!old.settings.join("engine.toml").exists());
        fs::remove_dir_all(&base).unwrap();
    }
}
