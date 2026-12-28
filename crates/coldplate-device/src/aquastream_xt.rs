use std::path::Path;
use std::thread;

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquastream_xt::{
    SECONDARY_REPORT, SETTINGS_REPORT_ID, SETTINGS_REQUEST_LEN, STATUS_REPORT_ID,
    STATUS_REPORT_LEN, Settings, Status, USB_PRODUCT_ID,
};

use crate::feature_status::{Device, FeatureStatus};
use crate::hidraw::{CONTROL_SPACING, Found};

pub type AquastreamXt = Device<Status>;

impl FeatureStatus for Status {
    const LABEL: &'static str = "aquastream XT";
    const COMMAND: &'static str = "coldplatectl aquastream-xt --serial NUMBER status";
    const PRODUCT_ID: u16 = USB_PRODUCT_ID;
    const REPORT_ID: u8 = STATUS_REPORT_ID;
    const REPORT_LEN: usize = STATUS_REPORT_LEN;

    fn decode(bytes: &[u8], serial: u16) -> Result<Self, String> {
        Self::parse(bytes, serial).map_err(|e| e.to_string())
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

impl AquastreamXt {
    pub fn read_settings(&self) -> Result<Vec<u8>, String> {
        self.hid()
            .get_feature_report_once(SETTINGS_REPORT_ID, SETTINGS_REQUEST_LEN)
            .map_err(|error| trf("Cannot read {0}. {1}", &[&Status::LABEL, &error]))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Refused(String),
    Unconfirmed(String),
}

impl Failure {
    pub fn message(self) -> String {
        match self {
            Self::Refused(message) | Self::Unconfirmed(message) => message,
        }
    }
}

pub fn changed() -> String {
    tr("The aquastream XT settings changed after the review. Nothing was written. Read them again.")
}

pub fn unconfirmed() -> String {
    tr(
        "The aquastream XT fan power change is unconfirmed. Read the settings again and check the fan before another change.",
    )
}

pub trait Port {
    fn read(&mut self) -> Result<Settings, String>;
    fn send(&mut self, report: &[u8]) -> Result<(), String>;
}

pub fn apply(
    port: &mut dyn Port,
    reviewed: &Settings,
    after: &Settings,
    keep: &mut dyn FnMut(&Settings, &Settings) -> Result<(), String>,
) -> Result<(), Failure> {
    if !reviewed.fan_manual() || !reviewed.only_fan_power_differs(after) || reviewed == after {
        return Err(Failure::Refused(tr(
            "Coldplate changes only the manual fan power of an aquastream XT. Nothing was written.",
        )));
    }
    if port.read().map_err(Failure::Refused)? != *reviewed {
        return Err(Failure::Refused(changed()));
    }
    keep(reviewed, after).map_err(Failure::Refused)?;
    let unsure = |error: String| Failure::Unconfirmed(format!("{} {error}", unconfirmed()));
    port.send(after.report()).map_err(unsure)?;
    const _: () = assert!(matches!(
        coldplate_proto::aquastream_xt::SAVE_KIND,
        coldplate_proto::hid_descriptor::ReportKind::Feature
    ));
    port.send(&SECONDARY_REPORT).map_err(unsure)?;
    if port.read().map_err(unsure)? != *after {
        return Err(Failure::Unconfirmed(unconfirmed()));
    }
    Ok(())
}

pub struct Writer(Device<Status>);

impl Writer {
    pub fn open(found: &Found, how_to_install: fn() -> String) -> Result<Self, String> {
        let device = Device::open_held(found, how_to_install)?;
        thread::sleep(CONTROL_SPACING);
        Ok(Self(device))
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }
}

impl Port for Writer {
    fn read(&mut self) -> Result<Settings, String> {
        self.0.read_status()?;
        Settings::parse(&self.0.read_settings()?).map_err(|error| error.to_string())
    }

    fn send(&mut self, report: &[u8]) -> Result<(), String> {
        self.0
            .hid()
            .set_feature_report(report)
            .map_err(|error| trf("Cannot write to {0}. {1}", &[&Status::LABEL, &error]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPTURE: [u8; 52] = [
        0x06, 0x0a, 0x00, 0x04, 0x00, 0x02, 0x08, 0x08, 0xda, 0x29, 0x70, 0x05, 0x03, 0x00, 0x10,
        0x04, 0x96, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x12, 0xc0, 0x12, 0x01, 0xff, 0x64, 0x00,
        0x02, 0xac, 0x0d, 0x64, 0x00, 0x64, 0x00, 0x64, 0x00, 0x60, 0x09, 0x04, 0x10, 0x4c, 0xff,
        0x00, 0x00, 0x83, 0x32, 0x4c, 0x1d, 0x00,
    ];

    #[derive(Default)]
    struct Pump {
        held: Vec<u8>,
        sent: Vec<Vec<u8>>,
        ignore_writes: bool,
        refuse_send: bool,
        log: Vec<&'static str>,
    }

    impl Port for Pump {
        fn read(&mut self) -> Result<Settings, String> {
            self.log.push("read");
            Settings::parse(&self.held).map_err(|e| e.to_string())
        }

        fn send(&mut self, report: &[u8]) -> Result<(), String> {
            self.log.push("send");
            if self.refuse_send {
                return Err("EPIPE".into());
            }
            self.sent.push(report.to_vec());
            if report[0] == SETTINGS_REPORT_ID && !self.ignore_writes {
                self.held = report.to_vec();
            }
            Ok(())
        }
    }

    fn run(pump: &mut Pump, reviewed: &Settings, after: &Settings) -> Result<(), Failure> {
        let mut kept = Vec::new();
        let result = apply(pump, reviewed, after, &mut |before, after| {
            kept.push([before.report(), after.report()].concat());
            Ok(())
        });
        if pump.sent.is_empty() {
            assert!(kept.len() <= 1);
        } else {
            assert_eq!(kept, vec![[reviewed.report(), after.report()].concat()]);
        }
        result
    }

    #[test]
    fn a_fan_power_write_sends_the_report_then_02_05_00_00_and_reads_back() {
        let reviewed = Settings::parse(&CAPTURE).unwrap();
        let after = reviewed.with_fan_power(0x66).unwrap();
        let mut pump = Pump {
            held: CAPTURE.to_vec(),
            ..Pump::default()
        };
        run(&mut pump, &reviewed, &after).unwrap();
        let mut expected = CAPTURE.to_vec();
        expected[0x1B] = 0x66;
        assert_eq!(pump.sent, vec![expected, vec![0x02, 0x05, 0x00, 0x00]]);
        assert_eq!(pump.log, ["read", "send", "send", "read"]);
        let undo = Settings::parse(&pump.held).unwrap();
        let mut back = Pump {
            held: pump.held.clone(),
            ..Pump::default()
        };
        run(&mut back, &undo, &reviewed).unwrap();
        assert_eq!(back.sent, vec![CAPTURE.to_vec(), SECONDARY_REPORT.to_vec()]);
        assert_eq!(back.held, CAPTURE);
    }

    #[test]
    fn a_changed_pump_or_a_wider_change_is_refused_before_any_send() {
        let reviewed = Settings::parse(&CAPTURE).unwrap();
        let after = reviewed.with_fan_power(0x66).unwrap();
        let mut moved = CAPTURE;
        moved[0x08] = 0x10;
        let mut pump = Pump {
            held: moved.to_vec(),
            ..Pump::default()
        };
        assert_eq!(
            run(&mut pump, &reviewed, &after),
            Err(Failure::Refused(changed()))
        );
        assert!(pump.sent.is_empty());
        let mut pump = Pump {
            held: CAPTURE.to_vec(),
            ..Pump::default()
        };
        let wider = Settings::parse(&moved).unwrap();
        assert!(matches!(
            run(&mut pump, &reviewed, &wider),
            Err(Failure::Refused(_))
        ));
        let mut automatic = CAPTURE;
        automatic[0x1A] = 0x02;
        let automatic = Settings::parse(&automatic).unwrap();
        let mut sneaked = automatic.report().to_vec();
        sneaked[0x1B] = 0x10;
        let sneaked = Settings::parse(&sneaked).unwrap();
        assert!(matches!(
            run(&mut pump, &automatic, &sneaked),
            Err(Failure::Refused(_))
        ));
        let mut long = CAPTURE.to_vec();
        long.resize(66, 0);
        let long = Settings::parse(&long).unwrap();
        assert!(matches!(
            run(&mut pump, &reviewed, &long),
            Err(Failure::Refused(_))
        ));
        assert!(pump.sent.is_empty());
        assert!(pump.log.is_empty());
    }

    #[test]
    fn a_failed_send_or_a_different_read_back_is_unconfirmed() {
        let reviewed = Settings::parse(&CAPTURE).unwrap();
        let after = reviewed.with_fan_power(0x66).unwrap();
        let mut pump = Pump {
            held: CAPTURE.to_vec(),
            refuse_send: true,
            ..Pump::default()
        };
        assert!(matches!(
            run(&mut pump, &reviewed, &after),
            Err(Failure::Unconfirmed(_))
        ));
        let mut pump = Pump {
            held: CAPTURE.to_vec(),
            ignore_writes: true,
            ..Pump::default()
        };
        assert_eq!(
            run(&mut pump, &reviewed, &after),
            Err(Failure::Unconfirmed(unconfirmed()))
        );
    }
}
