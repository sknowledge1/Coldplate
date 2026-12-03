use std::error::Error;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::Hidraw;
use coldplate_i18n::trf;
use coldplate_proto::versions::{self, FIRST_RUNNING, Look, NotRunning};

const LISTEN: Duration = Duration::from_secs(3);

pub struct Heard {
    pub name: &'static str,
    pub find: fn() -> io::Result<Vec<PathBuf>>,
    pub report_id: u8,
    pub firmware_offset: usize,
    pub known_len: usize,
    pub firmware_offset_confirmed: bool,
}

pub enum Listened {
    NoDevice,
    Heard(Option<Look>),
}

pub fn listen(heard: &Heard) -> Result<Listened, Box<dyn Error>> {
    let nodes = (heard.find)()?;
    let Some(node) = nodes.first() else {
        return Ok(Listened::NoDevice);
    };
    let mut hid = Hidraw::open_read_only(node).map_err(|error| {
        if error.kind() == io::ErrorKind::PermissionDenied {
            // i18n: {0} is a device file such as /dev/hidraw3
            trf(
                "no permission to open {0}. Install the Coldplate udev rule (packaging/udev/install-udev-rule.sh) and try again",
                &[&node.display()],
            )
        } else {
            // i18n: {0} is a device file such as /dev/hidraw3, {1} the reason
            trf("cannot open {0}: {1}", &[&node.display(), &error])
        }
    })?;
    let until = Instant::now() + LISTEN;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        let Some(report) = hid.read_input_report(left)? else {
            break;
        };
        let look = versions::look(
            &report,
            heard.report_id,
            heard.firmware_offset,
            heard.known_len,
        );
        if look != Look::NotAStatus {
            return Ok(Listened::Heard(Some(look)));
        }
    }
    Ok(Listened::Heard(None))
}

fn what(device: &str, not: Option<NotRunning>, known_len: usize) -> String {
    match not {
        None | Some(NotRunning::Silent) => {
            // i18n: printed by coldplatectl; {0} is the name of a device such as OCTO
            trf("the {0} sent no status report", &[&device])
        }
        Some(NotRunning::UpdateMode) => {
            // i18n: printed by coldplatectl; {0} is the name of a device such as OCTO
            trf("the {0} reports firmware version 1", &[&device])
        }
        Some(NotRunning::NotAVersion(firmware)) => {
            // i18n: printed by coldplatectl; {0} is the name of a device such as OCTO, {1} the number it reports, {2} a version number such as 1000
            trf(
                "the {0} reports firmware version {1}, below {2}",
                &[&device, &firmware, &FIRST_RUNNING],
            )
        }
        Some(NotRunning::Short {
            len,
            firmware: Some(firmware),
        }) => {
            // i18n: printed by coldplatectl; {0} is the name of a device such as OCTO, {1} and {3} numbers of bytes, {2} the firmware version the report holds
            trf(
                "the {0}'s status report has {1} bytes (firmware {2}), fewer than the {3} Coldplate reads",
                &[&device, &len, &firmware, &known_len],
            )
        }
        Some(NotRunning::Short {
            len,
            firmware: None,
        }) => {
            // i18n: printed by coldplatectl; {0} is the name of a device such as OCTO, {1} and {2} numbers of bytes
            trf(
                "the {0}'s status report has {1} bytes, fewer than the {2} Coldplate reads",
                &[&device, &len, &known_len],
            )
        }
    }
}

fn not_running(look: Option<Look>) -> Option<Option<NotRunning>> {
    match look {
        Some(Look::Running(_)) => None,
        Some(Look::Not(not)) => Some(Some(not)),
        Some(Look::NotAStatus) | None => Some(None),
    }
}

pub fn refuse_unless_running(heard: &Heard, look: Option<Look>) -> Result<(), String> {
    match not_running(look) {
        None => Ok(()),
        // i18n: printed by coldplatectl before a change; {0} says what the device showed
        Some(not) => Err(trf(
            "{0}, so nothing is sent to it",
            &[&what(heard.name, not, heard.known_len)],
        )),
    }
}

pub fn refuse_before_change(heard: &Heard, look: Option<Look>) -> Result<Option<String>, String> {
    match look {
        Some(Look::Not(not @ NotRunning::NotAVersion(_))) if !heard.firmware_offset_confirmed => {
            // i18n: printed by coldplatectl before a change; {0} says what the device showed
            Ok(Some(trf(
                "warning: {0}; where Coldplate reads the version is not confirmed on this device, so it sends all the same",
                &[&what(heard.name, Some(not), heard.known_len)],
            )))
        }
        _ => refuse_unless_running(heard, look).map(|()| None),
    }
}

pub fn refuse_firmware_1(heard: &Heard, look: Option<Look>) -> Result<Option<String>, String> {
    match not_running(look) {
        None => Ok(None),
        Some(Some(NotRunning::UpdateMode)) => refuse_unless_running(heard, look).map(|()| None),
        // i18n: printed by coldplatectl before it reads a device; {0} says what the device showed
        Some(not) => Ok(Some(trf(
            "warning: {0}; reading it all the same",
            &[&what(heard.name, not, heard.known_len)],
        ))),
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::octo::{STATUS_FIRMWARE_OFFSET, STATUS_REPORT_ID, STATUS_REPORT_LEN};
    use coldplate_proto::quadro;

    use super::*;

    const OCTO: Heard = Heard {
        name: "OCTO",
        find: coldplate_device::octo::Octo::find,
        report_id: STATUS_REPORT_ID,
        firmware_offset: STATUS_FIRMWARE_OFFSET,
        known_len: STATUS_REPORT_LEN,
        firmware_offset_confirmed: true,
    };

    fn recorded() -> Vec<u8> {
        let text = include_str!("../../coldplate-proto/testdata/status-firmware-1021.hex");
        let digits: String = text.lines().filter(|line| !line.starts_with('#')).collect();
        (0..digits.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
            .collect()
    }

    fn octo(report: &[u8]) -> Look {
        versions::look(report, OCTO.report_id, OCTO.firmware_offset, OCTO.known_len)
    }

    fn with_firmware(firmware: u16) -> Vec<u8> {
        let mut report = recorded();
        report[STATUS_FIRMWARE_OFFSET..STATUS_FIRMWARE_OFFSET + 2]
            .copy_from_slice(&firmware.to_be_bytes());
        report
    }

    #[test]
    fn a_write_goes_only_to_a_device_that_shows_a_running_firmware() {
        assert_eq!(
            refuse_before_change(&OCTO, Some(octo(&recorded()))),
            Ok(None)
        );
        assert!(refuse_before_change(&OCTO, Some(octo(&with_firmware(1)))).is_err());
        assert!(refuse_before_change(&OCTO, Some(octo(&with_firmware(0)))).is_err());
        assert!(refuse_before_change(&OCTO, Some(octo(&recorded()[..300]))).is_err());
        assert!(refuse_before_change(&OCTO, None).is_err());
    }

    #[test]
    fn a_188_byte_quadro_report_on_firmware_1028_passes() {
        let quadro = Heard {
            name: "QUADRO",
            find: coldplate_device::octo::Octo::find,
            report_id: quadro::STATUS_REPORT_ID,
            firmware_offset: STATUS_FIRMWARE_OFFSET,
            known_len: quadro::STATUS_REPORT_MIN_LEN,
            firmware_offset_confirmed: true,
        };
        let mut report = vec![0u8; 188];
        report[0] = quadro::STATUS_REPORT_ID;
        report[STATUS_FIRMWARE_OFFSET..STATUS_FIRMWARE_OFFSET + 2]
            .copy_from_slice(&1028u16.to_be_bytes());
        let look = versions::look(
            &report,
            quadro.report_id,
            quadro.firmware_offset,
            quadro.known_len,
        );
        assert_eq!(refuse_unless_running(&quadro, Some(look)), Ok(()));
    }

    #[test]
    fn a_read_is_refused_only_on_firmware_1() {
        assert_eq!(refuse_firmware_1(&OCTO, Some(octo(&recorded()))), Ok(None));
        assert!(refuse_firmware_1(&OCTO, Some(octo(&with_firmware(1)))).is_err());
        assert!(matches!(
            refuse_firmware_1(&OCTO, Some(octo(&with_firmware(0)))),
            Ok(Some(_))
        ));
        assert!(matches!(
            refuse_firmware_1(&OCTO, Some(octo(&recorded()[..300]))),
            Ok(Some(_))
        ));
        assert!(matches!(refuse_firmware_1(&OCTO, None), Ok(Some(_))));
    }
}
