use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use coldplate_i18n::{tr, trn};
use coldplate_proto::octo::{STATUS_REPORT_ID, blank_serial};

use crate::{CommandResult, highflow, print};

pub(crate) fn hex_lines(bytes: &[u8]) -> String {
    let mut text = String::new();
    for line in bytes.chunks(32) {
        text.push_str("    ");
        for byte in line {
            let _ = write!(text, "{byte:02x}");
        }
        text.push('\n');
    }
    text
}

pub(crate) fn serial_bytes(text: &str) -> Option<[u8; 4]> {
    let (first, second) = text.trim().split_once('-')?;
    let [a, b] = first.parse::<u16>().ok()?.to_be_bytes();
    let [c, d] = second.parse::<u16>().ok()?.to_be_bytes();
    Some([a, b, c, d])
}

pub(crate) fn without_serial(report: &mut [u8], octo: bool, serial: Option<[u8; 4]>) {
    if octo && report.first() == Some(&STATUS_REPORT_ID) {
        blank_serial(report);
    }
    let Some(serial) = serial else {
        return;
    };
    let mut at = 0;
    while at + serial.len() <= report.len() {
        if report[at..at + serial.len()] == serial {
            report[at..at + serial.len()].fill(0);
            at += serial.len();
        } else {
            at += 1;
        }
    }
}

pub(crate) const STATUS_FILE: &str = "input-01.bin";

pub(crate) fn own_dump(
    file: &Path,
    device_status: impl FnOnce() -> Option<Vec<u8>>,
    serial: impl Fn(&[u8]) -> Option<(u16, u16)>,
) -> bool {
    let Ok(saved) = fs::read(file.with_file_name(STATUS_FILE)) else {
        return false;
    };
    let Some(expected) = serial(&saved).filter(|pair| *pair != (0, 0)) else {
        return false;
    };
    device_status().is_some_and(|live| live.len() == saved.len() && serial(&live) == Some(expected))
}

pub(crate) fn dump_warning() -> String {
    // i18n: coldplatectl restore. input-01.bin is the status file saved by the dump command
    let line = tr(
        "Coldplate cannot match input-01.bin beside this file to the connected device. Check the report length and serial number.",
    );
    highflow::wrapped(&line)
}

pub(crate) fn preview_restore(count: usize, own: bool, allowed: bool) -> CommandResult {
    print(&format!(
        "Nothing written. Add --apply to write these {count} differences.\n"
    ))?;
    if !own && !allowed {
        // i18n: coldplatectl restore without --apply, after the line that the file may not be the device's own dump. --apply and --unknown-bytes stay as they are
        let line = tr("For these bytes, --apply needs --unknown-bytes too.");
        print(&format!("{line}\n"))?;
    }
    Ok(())
}

pub(crate) fn refuse_foreign_bytes(own: bool, unknown: usize, allowed: bool) -> CommandResult {
    if own || unknown == 0 || allowed {
        return Ok(());
    }
    // i18n: coldplatectl restore --apply of an OCTO, QUADRO, high flow NEXT or farbwerk 360; follows the line that the file may not be the device's own dump. --unknown-bytes stays as it is
    let refused = tr("Refused: nothing written. To write these bytes, add --unknown-bytes.");
    Err(refused.into())
}

pub(crate) fn unknown_bytes(
    offsets: &[usize],
    from: &[u8],
    to: &[u8],
    note: impl Fn(usize) -> Option<String>,
) -> String {
    if offsets.is_empty() {
        return String::new();
    }
    // i18n: coldplatectl restore and diff, before one line per byte such as "0x1a3: 40 -> 00"; {n} is a count of bytes
    let mut text = trn(
        "{n} byte outside the known settings differs:",
        "{n} bytes outside the known settings differ:",
        offsets.len(),
        &[],
    );
    text.push('\n');
    for &offset in offsets {
        let _ = write!(
            text,
            "{offset:#05x}: {:02x} -> {:02x}",
            from[offset], to[offset]
        );
        if let Some(note) = note(offset) {
            let _ = write!(text, " ({note})");
        }
        text.push('\n');
    }
    text
}

pub(crate) fn save_file(
    dir: &Path,
    name: &str,
    report: &[u8],
    summary: &mut String,
) -> CommandResult {
    let path = dir.join(name);
    fs::write(&path, report)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    writeln!(summary, "{} ({} bytes)", path.display(), report.len())?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::env;

    use coldplate_proto::{highflow, quadro};

    use super::*;

    pub(crate) const DUMP_SERIAL: std::ops::Range<usize> = 0x03..0x07;

    #[test]
    fn unknown_bytes_from_a_file_that_is_not_the_devices_own_dump_need_a_flag() {
        let folder = env::temp_dir().join(format!("coldplate-dump-check-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("feature-03.bin");
        let path = folder.join(STATUS_FILE);
        let check = |size, serial: fn(&[u8]) -> Option<(u16, u16)>| {
            let mut device = vec![0; size];
            device[0] = 1;
            device[DUMP_SERIAL].copy_from_slice(&[1, 2, 3, 4]);
            let own = || own_dump(&file, || Some(device.clone()), serial);
            assert!(!own());
            fs::write(&path, &device).unwrap();
            assert!(own());
            fs::write(&path, &device[..7]).unwrap();
            assert!(!own());
            let mut other = device.clone();
            other[DUMP_SERIAL.end - 1] = 5;
            fs::write(&path, other).unwrap();
            assert!(!own());
            fs::remove_file(&path).unwrap();
        };
        check(quadro::STATUS_REPORT_MIN_LEN, |report| {
            quadro::Status::parse(report).ok().map(|s| s.serial)
        });
        check(highflow::STATUS_REPORT_MIN_LEN, |report| {
            highflow::Status::parse(report).ok().map(|s| s.serial)
        });
        fs::remove_dir_all(&folder).unwrap();

        assert!(refuse_foreign_bytes(false, 1, false).is_err());
        assert!(refuse_foreign_bytes(false, 1, true).is_ok());
    }
}
