use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use coldplate_i18n::{tr, trf};
use coldplate_ipc::folders::Folders;
use coldplate_proto::devices::AQUAERO_4;

use crate::{AQUAERO, CommandResult, print};

pub(crate) enum Monitoring {
    Quadro,
    Boards,
}

impl Monitoring {
    fn readings(&self) -> String {
        match self {
            // i18n: readings that depend on monitoring; QUADRO is the name of a device
            Self::Quadro => tr("the QUADRO's readings and the values sent to its software sensors"),
            // i18n: readings that depend on monitoring; keep the device names as they are
            Self::Boards => tr(
                "the mainboard sensors and the readings of the D5 NEXT, LEAKSHIELD, aquastream, poweradjust, ampinel, farbwerk, high flow and farbwerk 360",
            ),
        }
    }
}

pub(crate) fn open_refused(node: &Path, error: &io::Error, monitoring: Monitoring) -> String {
    if coldplate_device::hidraw::held_by(error)
        != Some(coldplate_device::hidraw::HeldByColdplate::Service)
    {
        return coldplate_device::hidraw::open_refused(
            node,
            error,
            coldplate_ipc::udev::how_to_install,
        );
    }
    // i18n: the window is the Coldplate window
    let refused = tr(
        "A shared lock blocked the change, so nothing was written. Check which programs are using the device. If the Coldplate service is running, you can change settings and restore Coldplate backups in the window",
    );
    // i18n: {0} lists readings that depend on monitoring
    let stops = trf(
        "Stopping monitoring can interrupt {0} and any feed that uses them",
        &[&monitoring.readings()],
    );
    format!("{refused}. {stops}. {}", fallback())
}

pub(crate) fn fallback() -> String {
    // i18n: the end of an error printed by coldplatectl; a curve's fallback is its power without a reading
    tr(
        "A curve that reads one goes to its fallback when that reading's hold time runs out. At a fallback of 0 % some pumps stop and others run at full power",
    )
}

fn connected(products: &[u16]) -> bool {
    coldplate_device::hidraw::nodes(coldplate_proto::devices::USB_VENDOR_ID).is_ok_and(|found| {
        found
            .iter()
            .any(|device| products.contains(&device.product_id))
    })
}

fn aquaero_present() -> bool {
    connected(&[AQUAERO])
}

pub(crate) fn aquaero_for_quadro_present() -> bool {
    connected(&[AQUAERO, AQUAERO_4])
}

pub(crate) fn warn_octo_if_aquaero_present() -> CommandResult {
    if !aquaero_present() {
        return Ok(());
    }
    // i18n: coldplatectl set, restore and override of the OCTO, before writing; aquabus is the name of a connection between devices
    let text = tr(
        "Warning: an aquaero is connected too. If the OCTO is connected to it by aquabus, the \
         aquaero controls the OCTO's outputs, and what is written here has no effect on them.",
    );
    print(&format!("{text}\n"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keep {
    Copy,
    Nothing,
}

impl Keep {
    pub(crate) fn unless(no_keep: bool) -> Self {
        if no_keep { Self::Nothing } else { Self::Copy }
    }
}

const KEPT_OF_EACH: usize = 20;

pub(crate) fn serial_key(serial: &str) -> String {
    format!("{:08x}", coldplate_ipc::short_hash(serial.trim()))
}

fn device_key(node: &Path) -> String {
    coldplate_device::hidraw::nodes(coldplate_proto::devices::USB_VENDOR_ID)
        .ok()
        .and_then(|found| {
            found
                .into_iter()
                .find(|device| device.node.as_deref() == Some(node))
        })
        .map(|device| device.serial)
        .filter(|serial| !serial.trim().is_empty())
        .map_or_else(|| "unknown".to_string(), |serial| serial_key(&serial))
}

fn keep_before(device: &str, key: &str, report_id: u8, report: &[u8]) -> io::Result<PathBuf> {
    let folders = Folders::current().ok_or_else(|| {
        // i18n: reason coldplatectl gives when it cannot keep a copy; HOME stays as it is
        io::Error::new(io::ErrorKind::NotFound, tr("HOME is not set"))
    })?;
    let folder = folders.before_write.join(format!("{device}-{key}"));
    fs::create_dir_all(&folder)?;
    let kind = format!("-feature-{report_id:02x}.bin");
    let time = chrono::Utc::now().format("%Y-%m-%dT%H-%M-%S%.3fZ");
    let file = folder.join(format!("{time}{kind}"));
    if let Err(error) = fs::write(&file, report) {
        let _ = fs::remove_file(&file);
        return Err(error);
    }
    let mut older: Vec<PathBuf> = fs::read_dir(&folder)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            *path != file
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(&kind))
        })
        .collect();
    older.sort();
    let surplus = older.len().saturating_sub(KEPT_OF_EACH - 1);
    for old in &older[..surplus] {
        let _ = fs::remove_file(old);
    }
    Ok(file)
}

pub(crate) fn aquabus_address_warning(from: &dyn fmt::Display, to: &dyn fmt::Display) -> String {
    // i18n: coldplatectl, before a write that changes the address; aquabus is the name of a connection between devices; {0} and {1} are addresses
    let line = trf(
        "Warning: the aquabus address changes from {0} to {1}.",
        &[from, to],
    );
    format!("{line}\n")
}

fn without_home(path: &Path) -> String {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
        .map_or_else(
            || path.display().to_string(),
            |rest| format!("~/{}", rest.display()),
        )
}

pub(crate) fn keep_before_write(
    keep: Keep,
    device: &str,
    node: &Path,
    report: &[u8],
    names: bool,
) -> CommandResult {
    if keep == Keep::Nothing {
        return Ok(());
    }
    keep_copy(device, &device_key(node), report, names)
}

pub(crate) fn keep_copy(device: &str, key: &str, report: &[u8], names: bool) -> CommandResult {
    let report_id = report.first().copied().unwrap_or_default();
    let kept = keep_before(device, key, report_id, report).map_err(|error| {
        // i18n: error printed by coldplatectl before a write; {0} is the reason. --no-keep stays as it is
        trf(
            "cannot keep a copy of what the device holds now: {0}. Nothing written. Commands that offer --no-keep can skip the copy.",
            &[&error],
        )
    })?;
    let kept = without_home(&kept);
    let line = if names {
        // i18n: coldplatectl, before it writes names to a device; {0} is a file
        trf("The names as they were are kept in {0}.", &[&kept])
    } else {
        // i18n: coldplatectl, before it writes settings to a device; {0} is a file
        trf("The settings as they were are kept in {0}.", &[&kept])
    };
    print(&format!("{line}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_device::hidraw::Hidraw;

    #[test]
    fn a_shared_lock_does_not_call_for_stopping_monitoring() {
        let path = env::temp_dir().join(format!("coldplate-shared-{}", std::process::id()));
        let file = fs::File::create_new(&path).unwrap();
        let reader = Hidraw::open_for_service(&path, false).unwrap();
        let error = Hidraw::open_direct(&path).err().unwrap();
        drop(reader);
        drop(file);
        fs::remove_file(&path).unwrap();
        for monitoring in [Monitoring::Quadro, Monitoring::Boards] {
            let message = open_refused(&path, &error, monitoring);
            assert!(!message.contains("service is using"), "{message}");
            assert!(!message.contains("stop the service"), "{message}");
            assert!(!message.contains("switch off"), "{message}");
            assert!(message.contains("nothing was written"), "{message}");
            assert!(message.contains("window"), "{message}");
            assert!(message.contains("fallback"), "{message}");
        }
    }
}
