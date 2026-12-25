use std::fs;
use std::path::Path;

use super::{Failure, changed};

pub(super) fn newest_pair<T>(
    dir: &Path,
    stem: &str,
    report: usize,
    pick: impl Fn(&[u8]) -> Option<T>,
) -> Option<T> {
    ["pending", "interrupted", "bin"]
        .into_iter()
        .find_map(|ext| {
            let bytes = fs::read(dir.join(format!("{stem}.{ext}"))).ok()?;
            if ext == "interrupted" {
                let mut pairs = bytes.chunks_exact(2 * report);
                if !pairs.remainder().is_empty() {
                    return None;
                }
                pairs.find_map(&pick)
            } else {
                pick(&bytes)
            }
        })
}

pub(super) fn stage_pair(
    original: &Path,
    pending: &Path,
    reports: [&[u8]; 2],
    leads_here: impl Fn(&[u8]) -> bool,
) -> std::io::Result<Vec<u8>> {
    let dir = pending.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let folder = dir.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    if pending.try_exists()? {
        let prior = fs::read(pending)?;
        if leads_here(&prior) {
            let interrupted = pending.with_extension("interrupted");
            let mut history = prior;
            if interrupted.try_exists()? {
                let older = fs::read(&interrupted)?;
                let pairs = older.chunks_exact(history.len());
                if !pairs.remainder().is_empty() {
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                for pair in pairs {
                    if !leads_here(pair) {
                        history.extend_from_slice(pair);
                    }
                }
            }
            write_pair(&interrupted, &history)?;
        }
    }
    let pair = reports.concat();
    fs::File::open(original)?.sync_all()?;
    fs::File::open(dir)?.sync_all()?;
    fs::File::open(folder)?.sync_all()?;
    if let Some(parent) = folder.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::File::open(parent)?.sync_all()?;
    }
    if let Err(error) = write_pair(pending, &pair) {
        if pair_matches(pending, &pair) {
            let _ = discard_pair(pending);
        }
        return Err(error);
    }
    Ok(pair)
}

fn discard_pair(pending: &Path) -> std::io::Result<()> {
    fs::remove_file(pending)?;
    fs::File::open(pending.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?.sync_all()
}

pub(super) fn write_pair(path: &Path, pair: &[u8]) -> std::io::Result<()> {
    crate::profiles::write_whole(path, pair)?;
    fs::File::open(path)?.sync_all()?;
    fs::File::open(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?.sync_all()
}

pub(super) fn pair_matches(path: &Path, pair: &[u8]) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == pair.len() as u64)
        && fs::read(path).is_ok_and(|bytes| bytes == pair)
}

fn retire_pending(path: &Path, expected: &[u8]) -> std::io::Result<()> {
    let mut index = 0_u64;
    loop {
        let saved = path.with_extension(format!("conflict-{index}"));
        match fs::File::create_new(&saved) {
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                index += 1;
                continue;
            }
            result => drop(result?),
        }
        if let Err(error) = fs::rename(path, &saved) {
            let _ = fs::remove_file(saved);
            if error.kind() == std::io::ErrorKind::NotFound {
                return Ok(());
            }
            return Err(error);
        }
        return if pair_matches(&saved, expected) {
            discard_pair(&saved)
        } else {
            fs::File::open(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?.sync_all()
        };
    }
}

pub(super) fn staged_transfer<T>(
    pending: &Path,
    pair: &[u8],
    transfer: impl FnOnce() -> Result<T, Failure>,
) -> Result<T, Failure> {
    match transfer() {
        Ok(verified) => Ok(verified),
        Err(Failure::Refused(message)) => {
            if let Err(error) = retire_pending(pending, pair) {
                return Err(Failure::Refused(format!("{message} {error}")));
            }
            Err(Failure::Refused(message))
        }
        Err(Failure::Unconfirmed(message)) => {
            if !pair_matches(pending, pair)
                && let Err(error) =
                    retire_pending(pending, pair).and_then(|()| write_pair(pending, pair))
            {
                return Err(Failure::Unconfirmed(format!("{message} {error}")));
            }
            Err(Failure::Unconfirmed(message))
        }
    }
}

pub(super) fn confirm_pair(pending: &Path, pair: &[u8]) -> std::io::Result<()> {
    if !pair_matches(pending, pair) {
        return Err(std::io::Error::other(changed()));
    }
    write_pair(&pending.with_extension("bin"), pair)?;
    let interrupted = pending.with_extension("interrupted");
    if interrupted.try_exists()? {
        discard_pair(&interrupted)?;
    }
    retire_pending(pending, pair)
}

#[derive(PartialEq, Eq)]
pub(super) struct Revision {
    device: u64,
    inode: u64,
    seconds: i64,
    nanos: i64,
}

pub(super) fn recovery_files(dir: &Path, stem: &str) -> Result<[Option<Revision>; 4], String> {
    revisions(dir, "original.bin", stem)
}

pub(super) fn revisions(
    dir: &Path,
    original: &str,
    stem: &str,
) -> Result<[Option<Revision>; 4], String> {
    use std::os::unix::fs::MetadataExt;
    let revision = |path: &Path| match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(Revision {
            device: meta.dev(),
            inode: meta.ino(),
            seconds: meta.ctime(),
            nanos: meta.ctime_nsec(),
        })),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(changed()),
    };
    let original = revision(&dir.join(original))?.ok_or_else(changed)?;
    let pending = revision(&dir.join(format!("{stem}.pending")))?.ok_or_else(changed)?;
    let previous = revision(&dir.join(format!("{stem}.bin")))?;
    let interrupted = revision(&dir.join(format!("{stem}.interrupted")))?;
    Ok([Some(original), Some(pending), previous, interrupted])
}
