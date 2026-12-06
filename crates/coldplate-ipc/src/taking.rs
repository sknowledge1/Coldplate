use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::folders::{Folders, Note, Place, own_mark, sync_dir, sync_folder, write_synced};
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
    Unfinished { error: String },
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
        // i18n: a line of the event log; {0} is a folder, {1} says what went wrong
        Taken::Unfinished { error } => Some(trf(
            "The settings, profiles and logs in {0} are used. What is left of them where they were before cannot be removed: {1}. Each start tries again.",
            &[&shared.root.display(), error],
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
        } else if !may_take || !to_take(own, shared) {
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
                (Ok(None), _) if !late && has_old(own, shared) => {}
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
        && to_take(&own, &shared)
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Copying { ours: bool },
    Copied { ours: bool },
    Earlier { ours: bool },
    Unknown,
}

fn mark_text(old: &Folders, copied: bool) -> Vec<u8> {
    marked_by(old, &own_mark().unwrap_or_default(), copied)
}

fn marked_by(old: &Folders, machine: &str, copied: bool) -> Vec<u8> {
    let mut text = old.settings.as_os_str().as_bytes().to_vec();
    text.push(b'\n');
    text.extend_from_slice(machine.as_bytes());
    text.extend_from_slice(if copied { b"\ncopied\n" } else { b"\n" });
    text
}

fn mark(old: Option<&Folders>, new: &Folders) -> Option<Mark> {
    let text = match fs::read(new.taking_file()) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        read => read.unwrap_or_default(),
    };
    let ours = |from: &[u8]| {
        old.is_some_and(|old| mark_text(old, false).strip_suffix(b"\n") == Some(from))
    };
    let path = |from: &[u8]| {
        let mut lines = from.rsplitn(2, |byte| *byte == b'\n');
        let machine = lines.next().unwrap_or_default();
        machine.iter().all(u8::is_ascii_alphanumeric)
            && lines
                .next()
                .is_some_and(|path| path.first() == Some(&b'/') && !path.contains(&b'\n'))
    };
    let flatpak = crate::package::Kind::own() == Some(crate::package::Kind::Flatpak);
    Some(match text.as_slice() {
        b"flatpak\n" => Mark::Earlier { ours: flatpak },
        b"appimage\n" | b"source\n" => Mark::Earlier { ours: !flatpak },
        _ => match (text.strip_suffix(b"\ncopied\n"), text.strip_suffix(b"\n")) {
            (Some(copied), _) if path(copied) => Mark::Copied { ours: ours(copied) },
            (_, Some(copying)) if path(copying) => Mark::Copying {
                ours: ours(copying),
            },
            _ => Mark::Unknown,
        },
    })
}

fn ours(mark: Option<Mark>) -> bool {
    matches!(
        mark,
        Some(
            Mark::Copying { ours: true }
                | Mark::Copied { ours: true }
                | Mark::Earlier { ours: true }
        )
    )
}

fn copied(old: &Folders, new: &Folders) -> bool {
    old.copied_file().exists() || mark(Some(old), new) == Some(Mark::Copied { ours: true })
}

fn to_take(old: &Folders, new: &Folders) -> bool {
    old.copied_file().exists() || has_old(old, new) || ours(mark(Some(old), new))
}

pub fn own_first(own: Option<&Folders>, new: &Folders) -> bool {
    own.is_some_and(|own| has_old(own, new))
        || (!own.is_some_and(|own| own.copied_file().exists())
            && !matches!(mark(own, new), None | Some(Mark::Copied { .. })))
}

pub fn has_old(old: &Folders, new: &Folders) -> bool {
    old.settings != new.settings
        && !copied(old, new)
        && items(old, new)
            .iter()
            .any(|(from, _)| from.symlink_metadata().is_ok())
}

fn not_from(old: &Folders, new: &Folders) -> bool {
    items(old, new)
        .iter()
        .any(|(from, to)| to.symlink_metadata().is_ok() && from.symlink_metadata().is_err())
}

pub fn has_settings(folders: &Folders) -> bool {
    SETTINGS[..COUNT_AS_SETTINGS]
        .iter()
        .any(|name| folders.settings.join(name).exists())
}

pub fn older_exports() -> Vec<PathBuf> {
    let under = |config: &str, data: &str| {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let data = home.join(data).join("coldplate");
        Some(Folders::apart(
            &home.join(config).join("coldplate"),
            &data,
            &data,
        ))
    };
    let flatpak = format!(".var/app/{}", crate::APP_ID);
    [
        Folders::own(),
        under(".config", ".local/share"),
        under(&format!("{flatpak}/config"), &format!("{flatpak}/data")),
    ]
    .into_iter()
    .flatten()
    .filter(|older| {
        !older.exports.is_dir()
            || older.copied_file().exists()
            || Folders::shared().is_some_and(|shared| copied(older, &shared))
    })
    .map(|older| older.exports)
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
        (folder.as_path() != now).then(|| now.join(rest))
    })
}

pub fn moved_setting(file: &Path, old: &Folders, new: &Folders) -> Option<PathBuf> {
    let file = std::path::absolute(file).ok()?;
    let name = file.file_name()?;
    let folder = file.parent()?;
    let same = folder == old.settings
        || fs::canonicalize(folder)
            .is_ok_and(|folder| fs::canonicalize(&old.settings).is_ok_and(|old| folder == old));
    (same && old.settings != new.settings && SETTINGS.iter().any(|known| name == *known))
        .then(|| new.settings.join(name))
}

pub fn take(old: &Folders, new: &Folders, kind: &str) -> io::Result<Taken> {
    let copied = old.copied_file();
    if copied.exists() {
        let folder = PathBuf::from(OsString::from_vec(fs::read(&copied).unwrap_or_default()));
        let taken = if folder.is_absolute() {
            Taken::Kept { folder, files: 0 }
        } else {
            Taken::Moved { files: 0 }
        };
        return Ok(finish(old, new, kind, Some(&copied), taken));
    }
    let marked = mark(Some(old), new);
    if marked == Some(Mark::Copied { ours: true }) {
        let mark = new.taking_file();
        return Ok(finish(
            old,
            new,
            kind,
            Some(&mark),
            Taken::Moved { files: 0 },
        ));
    }
    if !has_old(old, new) {
        return Ok(if ours(marked) {
            finish(old, new, kind, None, Taken::Moved { files: 0 })
        } else {
            Taken::Nothing
        });
    }
    let keep = has_settings(new)
        && match marked {
            None | Some(Mark::Copied { .. } | Mark::Earlier { ours: false } | Mark::Unknown) => {
                true
            }
            Some(Mark::Earlier { ours: true }) => not_from(old, new),
            Some(Mark::Copying { .. }) => false,
        };
    if keep {
        let folder = kept_folder(new, kind)?;
        let kept = Folders::under(&folder);
        let files = copy_all(&items(old, &kept), false)?;
        for pick in [
            (|folders| &folders.baselines) as fn(&Folders) -> &PathBuf,
            |folders| &folders.found,
            |folders| &folders.before_write,
        ] {
            copy_all(&[(pick(old).clone(), pick(new).clone())], true)?;
        }
        sync_up(&items(old, &kept), new);
        sync_up(&items(old, new), new);
        fs::create_dir_all(&old.settings)?;
        write_synced(&copied, folder.as_os_str().as_bytes())?;
        return Ok(finish(old, new, kind, None, Taken::Kept { folder, files }));
    }
    fs::create_dir_all(&new.root)?;
    let mark = new.taking_file();
    write_synced(&mark, &mark_text(old, false))?;
    let files = copy_all(&items(old, new), false)?;
    sync_up(&items(old, new), new);
    write_synced(&mark, &mark_text(old, true))?;
    Ok(finish(old, new, kind, None, Taken::Moved { files }))
}

fn finish(old: &Folders, new: &Folders, kind: &str, whole: Option<&Path>, taken: Taken) -> Taken {
    finished(old, new, kind, whole, taken).unwrap_or_else(|error| Taken::Unfinished {
        error: error.to_string(),
    })
}

fn finished(
    old: &Folders,
    new: &Folders,
    kind: &str,
    whole: Option<&Path>,
    mut taken: Taken,
) -> io::Result<Taken> {
    if let Some(whole) = whole
        && let Ok(since) = fs::metadata(whole).and_then(|mark| mark.modified())
        && let Some(newest) = items(old, new)
            .iter()
            .filter_map(|(from, _)| newest(from))
            .max()
        && (newest > since || since > SystemTime::now())
    {
        let folder = kept_folder(new, kind)?;
        let kept = Folders::under(&folder);
        let files = copy_all(&items(old, &kept), false)?;
        sync_up(&items(old, &kept), new);
        write_synced(whole, &fs::read(whole)?)?;
        if newest > SystemTime::now() {
            let _ = File::options()
                .write(true)
                .open(whole)
                .and_then(|mark| mark.set_modified(newest));
        }
        taken = Taken::Kept { folder, files };
    }
    remove_all(old, new)?;
    if ours(mark(Some(old), new)) {
        let mark = new.taking_file();
        fs::remove_file(&mark).map_err(at(&mark))?;
        sync_folder(&mark);
    }
    let copied = old.copied_file();
    match fs::remove_file(&copied) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        removed => removed.map_err(at(&copied))?,
    }
    Ok(taken)
}

fn newest(path: &Path) -> Option<SystemTime> {
    use std::os::unix::fs::MetadataExt as _;

    let metadata = path.symlink_metadata().ok()?;
    if metadata.is_dir() {
        return fs::read_dir(path)
            .ok()?
            .filter_map(|entry| newest(&entry.ok()?.path()))
            .max();
    }
    let changed = UNIX_EPOCH
        + Duration::new(
            u64::try_from(metadata.ctime()).ok()?,
            u32::try_from(metadata.ctime_nsec()).ok()?,
        );
    Some(
        metadata
            .modified()
            .map_or(changed, |written| written.max(changed)),
    )
}

fn kept_folder(new: &Folders, kind: &str) -> io::Result<PathBuf> {
    let kept = new.root.join("kept");
    fs::create_dir_all(&kept)?;
    let name = format!("{}-{kind}", stamp());
    let mut folder = kept.join(&name);
    for count in 2.. {
        match fs::create_dir(&folder) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                folder = kept.join(format!("{name}-{count}"));
            }
            made => return made.map(|()| folder),
        }
    }
    unreachable!()
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> io::Error + '_ {
    move |error| io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn sync_up(items: &[(PathBuf, PathBuf)], new: &Folders) {
    let top = new.root.parent().unwrap_or(&new.root);
    for (_, to) in items {
        for folder in to.ancestors().skip(1) {
            sync_dir(folder);
            if folder == top {
                break;
            }
        }
    }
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
        sync_dir(to);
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
            fs::remove_dir_all(&from)
        } else {
            fs::remove_file(&from)
        }
        .map_err(at(&from))?;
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
    fn pump_marks_written_where_a_whole_copy_came_from_go_to_kept_and_the_copy_stays() {
        use std::os::unix::fs::PermissionsExt as _;
        let theirs = "[pump_outputs.TEST0001]\nfan3 = true\n";
        let later = "[pump_outputs.TEST0001]\nfan2 = true\n";
        for there in [None, Some(theirs)] {
            let (base, old, new) = folders("cut");
            if let Some(there) = there {
                fs::create_dir_all(&new.settings).unwrap();
                fs::write(new.engine_file(), there).unwrap();
            }
            let stuck = old.profiles.join("TEST0001");
            fs::set_permissions(&stuck, fs::Permissions::from_mode(0o555)).unwrap();
            let Taken::Unfinished { error } = take(&old, &new, "appimage").unwrap() else {
                panic!("not cut off");
            };
            assert!(error.contains(&*old.profiles.to_string_lossy()), "{error}");
            let marks = there.unwrap_or(ENGINE);
            assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), marks);
            assert!(!has_old(&old, &new) && !own_first(Some(&old), &new));
            let first = fs::read_dir(new.root.join("kept")).map_or(0, Iterator::count);

            thread::sleep(Duration::from_millis(50));
            fs::write(old.engine_file(), later).unwrap();
            let kept = || -> Vec<PathBuf> {
                fs::read_dir(new.root.join("kept")).map_or_else(
                    |_| Vec::new(),
                    |folders| folders.map(|folder| folder.unwrap().path()).collect(),
                )
            };
            for _ in 0..2 {
                let again = take(&old, &new, "appimage").unwrap();
                assert!(matches!(again, Taken::Unfinished { .. }), "{again:?}");
                assert_eq!(kept().len(), first + 1);
                assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), marks);
            }
            fs::set_permissions(&stuck, fs::Permissions::from_mode(0o755)).unwrap();
            let last = take(&old, &new, "appimage").unwrap();
            assert!(
                matches!(
                    last,
                    Taken::Moved { files: 0 } | Taken::Kept { files: 0, .. }
                ),
                "{last:?}"
            );
            assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), marks);
            assert!(kept().iter().any(|folder| {
                fs::read_to_string(folder.join("settings/engine.toml"))
                    .is_ok_and(|text| text == later)
            }));
            assert_eq!(kept().len(), first + 1);
            assert!(!old.engine_file().exists() && !old.profiles.exists());
            assert!(!old.copied_file().exists() && !new.taking_file().exists());
            assert_eq!(take(&old, &new, "appimage").unwrap(), Taken::Nothing);
            fs::remove_dir_all(&base).unwrap();
        }
    }

    #[test]
    fn pump_marks_in_the_folder_stay_in_use_beside_an_older_set_without_settings() {
        let (base, old, new) = folders("bare");
        fs::remove_dir_all(&old.settings).unwrap();
        fs::create_dir_all(&new.settings).unwrap();
        fs::write(new.engine_file(), ENGINE).unwrap();
        let taken = take(&old, &new, "appimage").unwrap();
        assert!(matches!(taken, Taken::Kept { .. }), "{taken:?}");
        assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), ENGINE);
        assert!(!has_old(&old, &new) && !own_first(Some(&old), &new));
        assert_eq!(take(&old, &new, "appimage").unwrap(), Taken::Nothing);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pump_marks_of_another_installations_copy_are_never_lost_or_used_half_made() {
        use std::os::unix::fs::PermissionsExt as _;
        let engine = |folders: &Folders| fs::read_to_string(folders.engine_file()).unwrap();
        let (base, old, new) = folders("other");
        let flatpak = Folders::apart(
            &base.join("flatpak/config"),
            &base.join("flatpak/data"),
            &base.join("flatpak/state"),
        );
        fs::create_dir_all(&new.settings).unwrap();
        fs::write(new.engine_file(), "[pump_outputs.TEST0001]\n").unwrap();
        fs::write(new.taking_file(), mark_text(&old, false)).unwrap();
        assert_eq!(take(&flatpak, &new, "flatpak").unwrap(), Taken::Nothing);
        assert_eq!(fs::read(new.taking_file()).unwrap(), mark_text(&old, false));
        assert!(own_first(Some(&flatpak), &new));
        assert_eq!(
            take(&old, &new, "appimage").unwrap(),
            Taken::Moved { files: 4 }
        );
        assert_eq!(engine(&new), ENGINE);
        assert!(!new.root.join("kept").exists() && !new.taking_file().exists());
        fs::remove_dir_all(&base).unwrap();

        let (base, old, new) = folders("whole");
        let stuck = old.profiles.join("TEST0001");
        fs::set_permissions(&stuck, fs::Permissions::from_mode(0o555)).unwrap();
        let cut = take(&old, &new, "appimage").unwrap();
        assert!(matches!(cut, Taken::Unfinished { .. }), "{cut:?}");
        fs::create_dir_all(&flatpak.settings).unwrap();
        fs::write(flatpak.engine_file(), LATER).unwrap();
        let Taken::Kept { folder, .. } = take(&flatpak, &new, "flatpak").unwrap() else {
            panic!("not kept");
        };
        assert_eq!(engine(&new), ENGINE);
        assert_eq!(engine(&Folders::under(&folder)), LATER);
        assert!(!own_first(Some(&flatpak), &new));
        fs::set_permissions(&stuck, fs::Permissions::from_mode(0o755)).unwrap();
        let finished = take(&old, &new, "appimage").unwrap();
        assert_eq!(finished, Taken::Moved { files: 0 });
        assert_eq!(engine(&new), ENGINE);
        assert!(!new.taking_file().exists() && !old.profiles.exists());
        fs::remove_dir_all(&base).unwrap();

        let (base, old, new) = folders("synced");
        let theirs = "[pump_outputs.OTHER001]\nfan1 = true\n";
        let elsewhere = marked_by(&old, "0000beef", true);
        fs::create_dir_all(&new.settings).unwrap();
        fs::write(new.engine_file(), theirs).unwrap();
        fs::write(new.taking_file(), &elsewhere).unwrap();
        assert!(has_old(&old, &new) && own_first(Some(&old), &new));
        let Taken::Kept { folder, .. } = take(&old, &new, "appimage").unwrap() else {
            panic!("not kept");
        };
        assert_eq!(engine(&new), theirs);
        assert_eq!(engine(&Folders::under(&folder)), ENGINE);
        assert_eq!(fs::read(new.taking_file()).unwrap(), elsewhere);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pump_marks_of_a_set_an_earlier_build_began_to_move_are_copied_while_the_folder_is_empty() {
        let (base, old, new) = folders("earlier");
        fs::create_dir_all(&new.root).unwrap();
        fs::write(new.taking_file(), "appimage\n").unwrap();
        assert_eq!(
            take(&old, &new, "appimage").unwrap(),
            Taken::Moved { files: 4 }
        );
        assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), ENGINE);
        assert!(!new.root.join("kept").exists() && !new.taking_file().exists());

        fs::write(new.taking_file(), "appimage\n").unwrap();
        fs::write(old.engine_file(), "").unwrap();
        let Taken::Kept { folder, .. } = take(&old, &new, "appimage").unwrap() else {
            panic!("not kept");
        };
        assert!(folder.join("settings/engine.toml").exists());
        assert_eq!(fs::read_to_string(new.engine_file()).unwrap(), ENGINE);
        assert!(!new.taking_file().exists() && !has_old(&old, &new));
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
