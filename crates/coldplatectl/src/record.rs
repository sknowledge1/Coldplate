use std::error::Error;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found, Hidraw};
use coldplate_i18n::{tr, trf, trn};
use coldplate_proto::{devices, octo};

use crate::{CommandResult, blank_status_serial, hex_lines, serial_bytes, serial_is_blanked};

pub struct Wanted<'a> {
    pub file: Option<&'a Path>,
    pub node: Option<&'a Path>,
    pub seconds: u64,
    pub changes: bool,
    pub with_serial: bool,
}

fn chosen(node: Option<&Path>) -> Result<(Found, PathBuf), Box<dyn Error>> {
    let found = hidraw::nodes(devices::USB_VENDOR_ID)?;
    let with_node = |device: Found, wanted: bool| {
        let path = device.node.clone()?;
        wanted.then_some((device, path))
    };
    let picked = match node {
        Some(node) => found
            .into_iter()
            .find_map(|device| {
                let wanted = device.node.as_deref() == Some(node);
                with_node(device, wanted)
            })
            .ok_or_else(|| {
                // i18n: error printed by coldplatectl record; {0} is a device file such as /dev/hidraw3; coldplatectl probe stays as it is
                trf(
                    "{0} is not the node of an Aqua Computer device. coldplatectl probe names each device's node.",
                    &[&node.display()],
                )
            })?,
        None => found
            .into_iter()
            .find_map(|device| {
                let wanted = device.product_id == octo::USB_PRODUCT_ID;
                with_node(device, wanted)
            })
            .ok_or_else(|| {
                // i18n: error printed by coldplatectl record; --node stays as it is
                tr("no OCTO is connected. Name another device's node with --node.")
            })?,
    };
    Ok(picked)
}

fn opened(path: &Path) -> Result<Hidraw, Box<dyn Error>> {
    Hidraw::open_read_only(path).map_err(|error| {
        if error.kind() == io::ErrorKind::PermissionDenied {
            // i18n: {0} is a device file such as /dev/hidraw3
            trf(
                "no permission to open {0}. Install the Coldplate udev rule (packaging/udev/install-udev-rule.sh) and try again",
                &[&path.display()],
            )
            .into()
        } else {
            // i18n: {0} is a device file such as /dev/hidraw3, {1} the reason
            trf("cannot open {0}: {1}", &[&path.display(), &error]).into()
        }
    })
}

fn each_report(
    device: &mut Hidraw,
    seconds: u64,
    mut each: impl FnMut(Duration, Vec<u8>) -> CommandResult,
) -> CommandResult {
    let start = Instant::now();
    let until = start.checked_add(Duration::from_secs(seconds));
    loop {
        let left = match until {
            Some(until) => match until.checked_duration_since(Instant::now()) {
                Some(left) => left,
                None => break,
            },
            None => Duration::MAX,
        };
        let Some(report) = device.read_input_report(left)? else {
            break;
        };
        each(start.elapsed(), report)?;
    }
    Ok(())
}

fn changed_runs(old: &[u8], new: &[u8]) -> Vec<String> {
    let mut runs = Vec::new();
    let mut at = 0;
    while at < new.len() {
        if old[at] == new[at] {
            at += 1;
            continue;
        }
        let start = at;
        while at < new.len() && old[at] != new[at] {
            at += 1;
        }
        let hex = |bytes: &[u8]| {
            bytes.iter().fold(String::new(), |mut text, byte| {
                let _ = write!(text, "{byte:02x}");
                text
            })
        };
        runs.push(format!(
            "{start:#05x}: {} -> {}",
            hex(&old[start..at]),
            hex(&new[start..at])
        ));
    }
    runs
}

fn changes_line(last: &mut Vec<Vec<u8>>, elapsed: Duration, report: Vec<u8>) -> String {
    let time = format!("+{:.3} s", elapsed.as_secs_f64());
    let same_kind = last
        .iter_mut()
        .find(|old| old.len() == report.len() && old.first() == report.first());
    let Some(old) = same_kind else {
        let text = format!(
            "{time} 0x{:02x} ({} bytes)\n{}",
            report.first().copied().unwrap_or(0),
            report.len(),
            hex_lines(&report)
        );
        last.push(report);
        return text;
    };
    let runs = changed_runs(old, &report);
    *old = report;
    runs.iter().fold(String::new(), |mut text, run| {
        let _ = writeln!(text, "{time} {run}");
        text
    })
}

fn new_file(name: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(name)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                // i18n: error printed by coldplatectl record; {0} is a file name
                trf(
                    "{0} exists already. coldplatectl record writes only a new file.",
                    &[&name.display()],
                )
            } else {
                // i18n: {0} is a file name, {1} the reason
                trf("cannot write {0}: {1}", &[&name.display(), &error])
            }
        })
}

pub fn record(wanted: &Wanted) -> CommandResult {
    let (found, path) = chosen(wanted.node)?;
    let serial = serial_bytes(&found.serial);
    if !wanted.with_serial && !serial_is_blanked(found.product_id, serial) {
        // i18n: error printed by coldplatectl record; --with-serial stays as it is
        return Err(tr(
            "cannot tell this device's serial number, so its reports are not recorded. --with-serial records them with it.",
        )
        .into());
    }
    let mut device = opened(&path)?;
    let mut file = match wanted.file {
        Some(name) => Some((new_file(name)?, name)),
        None => None,
    };
    // i18n: coldplatectl record, before the reports; {0} is a device name such as OCTO, {1} a device file such as /dev/hidraw3, {2} a number of seconds
    let start = trf(
        "Recording {0} at {1} for {2} s. Nothing is sent to it.",
        &[
            &devices::display_name(found.product_id, &found.name),
            &path.display(),
            &wanted.seconds,
        ],
    );
    let mut out = io::stdout().lock();
    let closed = |_| crate::OutputClosed;
    writeln!(out, "{start}").map_err(closed)?;
    let mut last = Vec::new();
    let mut count = 0usize;
    each_report(&mut device, wanted.seconds, |elapsed, mut report| {
        if !wanted.with_serial {
            blank_status_serial(&mut report, found.product_id, serial);
        }
        count += 1;
        if let Some((file, name)) = file.as_mut() {
            let mut line = chrono::Utc::now()
                .format("%Y-%m-%dT%H:%M:%S%.3fZ ")
                .to_string();
            for byte in &report {
                let _ = write!(line, "{byte:02x}");
            }
            line.push('\n');
            file.write_all(line.as_bytes())
                .map_err(|error| trf("cannot write {0}: {1}", &[&name.display(), &error]))?;
        }
        if wanted.changes {
            out.write_all(changes_line(&mut last, elapsed, report).as_bytes())
                .map_err(closed)?;
        }
        Ok(())
    })?;
    let done = match file {
        // i18n: coldplatectl record, at the end; {n} is a count of reports, {0} a file name
        Some((_, name)) => trn(
            "{n} report written to {0}.",
            "{n} reports written to {0}.",
            count,
            &[&name.display()],
        ),
        // i18n: coldplatectl record --changes without a file, at the end; {n} is a count of reports
        None => trn("{n} report read.", "{n} reports read.", count, &[]),
    };
    writeln!(out, "{done}").map_err(closed)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_file_is_never_opened_as_the_file_to_write() {
        assert!(new_file(Path::new("/dev/null")).is_err());
    }
}
