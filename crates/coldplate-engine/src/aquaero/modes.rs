use std::fs::{self, File};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use coldplate_device::aquaero::Aquaero;
pub(super) use coldplate_device::aquaero::mode_unconfirmed as uncertain;
use coldplate_ipc::aquaero::ModeChange;
use coldplate_ipc::i18n::trf;
use coldplate_proto::aquaero::{OUTPUT_COUNT, OutputMode, SETTINGS_REPORT_LEN, Settings, Status};

pub(super) fn folder(root: &Path, serial: &str, status: Status) -> PathBuf {
    root.join(format!(
        "aquaero-{}-{}-{}",
        crate::readings::serial_id(serial),
        status.hardware,
        status.firmware
    ))
}

fn load(path: &Path, length: usize) -> io::Result<Vec<u8>> {
    let info = fs::symlink_metadata(path)?;
    if !info.is_file() || info.len() != length as u64 || info.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    fs::read(path)
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_added_extension("tmp");
    if let Err(error) = fs::remove_file(&temporary)
        && error.kind() != io::ErrorKind::NotFound
    {
        return Err(error);
    }
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(temporary, path)?;
    if load(path, bytes.len())? != bytes {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn undo(pair: &[u8], current: &Settings, status: Status) -> Option<ModeChange> {
    let (before, after) = pair.split_at_checked(SETTINGS_REPORT_LEN)?;
    if current.as_report() != after {
        return None;
    }
    let before = Settings::from_report(before).ok()?;
    let index = (0..OUTPUT_COUNT).find(|&i| before.mode_byte(i) != current.mode_byte(i))?;
    let mode = before.mode(index).ok()?;
    let model = status.writable_model().ok()?;
    if !model.can_pwm(index) || current.with_modes(&[(index, mode)], model).ok()? != before {
        return None;
    }
    Some(ModeChange {
        output: u8::try_from(index + 1).ok()?,
        pwm: mode == OutputMode::Pwm,
    })
}

pub(super) fn previous(dir: &Path, current: &Settings, status: Status) -> Option<ModeChange> {
    ["mode.pending", "mode.bin"].into_iter().find_map(|file| {
        let bytes = load(&dir.join(file), 2 * SETTINGS_REPORT_LEN).ok()?;
        undo(&bytes, current, status)
    })
}

fn confirm(dir: &Path) -> io::Result<()> {
    fs::rename(dir.join("mode.pending"), dir.join("mode.bin"))?;
    File::open(dir)?.sync_all()
}

fn keep(dir: &Path, before: &Settings, after: &Settings, status: Status) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let info = fs::symlink_metadata(dir)?;
    if !info.is_dir() || info.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let original = dir.join("original.bin");
    if !original.try_exists()? {
        replace(&original, before.as_report())?;
    } else {
        let bytes = load(&original, SETTINGS_REPORT_LEN)?;
        Settings::from_report(&bytes).map_err(io::Error::other)?;
    }
    let pending = dir.join("mode.pending");
    if pending.try_exists()? {
        let pair = load(&pending, 2 * SETTINGS_REPORT_LEN)?;
        if undo(&pair, before, status).is_some() {
            confirm(dir)?;
        }
    }
    replace(&pending, &[before.as_report(), after.as_report()].concat())?;
    File::open(dir)?.sync_all()?;
    File::open(dir.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()
}

pub(super) fn change(
    device: &mut Aquaero,
    status: Status,
    before: &Settings,
    change: ModeChange,
    dir: &Path,
    check: impl Fn() -> Result<(), String>,
) -> Result<Settings, String> {
    let index = usize::from(change.output)
        .checked_sub(1)
        .ok_or_else(super::changed)?;
    let mode = if change.pwm {
        OutputMode::Pwm
    } else {
        OutputMode::Dc
    };
    let stored = device.change_mode(
        status,
        before,
        index,
        mode,
        |after| {
            keep(dir, before, after, status).map_err(|error| {
                trf(
                    "Could not back up the aquaero settings. Nothing was written. {0}",
                    &[&error],
                )
            })
        },
        check,
    )?;
    confirm(dir).map_err(|error| format!("{} {error}", uncertain()))?;
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::aquaero::{Model, SETTINGS_REPORT_ID, STRUCTURE_VERSION};

    fn reports(hardware: u16, index: usize) -> (Status, Settings, Settings) {
        let status = Status {
            hardware,
            firmware: 2104,
            structure: STRUCTURE_VERSION,
        };
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        report[SETTINGS_REPORT_LEN - 1] = 0xb7;
        let before = Settings::from_report(&report).unwrap();
        let after = before
            .with_modes(&[(index, OutputMode::Pwm)], status.model().unwrap())
            .unwrap();
        (status, before, after)
    }

    #[test]
    fn a_restart_offers_only_the_exact_reverse_of_one_supported_mode_change() {
        for (hardware, index) in [(5600, 3), (6000, 1)] {
            let (status, before, after) = reports(hardware, index);
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            let output = (index + 1) as u8;
            let reverse = Some(ModeChange { output, pwm: false });
            keep(&dir, &before, &after, status).unwrap();
            let original = dir.join("original.bin");
            assert_eq!(fs::read(&original).unwrap(), before.as_report());
            assert_eq!(fs::metadata(&original).unwrap().mode() & 0o777, 0o600);
            assert_eq!(previous(&dir, &before, status), None);
            assert_eq!(previous(&dir, &after, status), reverse);
            keep(&dir, &after, &before, status).unwrap();
            assert_eq!(previous(&dir, &after, status), reverse);
            assert_eq!(fs::read(&original).unwrap(), before.as_report());
            confirm(&dir).unwrap();
            assert_eq!(previous(&dir, &after, status), None);
            assert_eq!(
                previous(&dir, &before, status),
                Some(ModeChange { output, pwm: true })
            );
            let mut other = before.as_report().to_vec();
            other[SETTINGS_REPORT_LEN - 1] ^= 1;
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(previous(&dir, &other, status), None);
            let other = folder(root.path(), "second", status);
            assert_eq!(previous(&other, &before, status), None);
        }
    }

    #[test]
    fn recovery_rejects_incomplete_pairs_other_modes_and_unrelated_bytes() {
        let (status, before, after) = reports(6000, 0);
        let mut pair = [before.as_report(), after.as_report()].concat();
        assert_eq!(undo(&pair[..3000], &after, status), None);
        assert_eq!(
            undo(
                &pair,
                &after,
                Status {
                    hardware: 5600,
                    ..status
                }
            ),
            None
        );
        pair[SETTINGS_REPORT_LEN - 1] ^= 1;
        assert_eq!(undo(&pair, &after, status), None);
        pair[SETTINGS_REPORT_LEN - 1] ^= 1;
        pair[539] = 1;
        assert_eq!(undo(&pair, &after, status), None);
        let other = before
            .with_modes(&[(1, OutputMode::Pwm)], Model::Aquaero6)
            .unwrap();
        let two = [other.as_report(), after.as_report()].concat();
        assert_eq!(undo(&two, &after, status), None);
    }

    #[test]
    fn a_failed_backup_leaves_the_pending_change_recoverable() {
        let (status, before, after) = reports(5600, 3);
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "demo", status);
        keep(&dir, &before, &after, status).unwrap();
        fs::create_dir(dir.join("mode.pending.tmp")).unwrap();
        assert!(keep(&dir, &after, &before, status).is_err());
        assert_eq!(
            previous(&dir, &after, status),
            Some(ModeChange {
                output: 4,
                pwm: false
            })
        );
        assert_eq!(previous(&dir, &before, status), None);
    }
}
