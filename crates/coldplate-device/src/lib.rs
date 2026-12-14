#![warn(clippy::unwrap_used, clippy::expect_used)]

pub mod ampinel;
pub mod aquaero;
pub mod aquastream;
pub mod aquastream_xt;
pub mod d5next;
pub mod farbwerk360;
pub mod farbwerk_usb;
pub mod feature_status;
pub mod hidraw;
pub mod highflow;
pub mod highflow_usb;
pub mod leakshield;
pub mod octo;
pub mod poweradjust3;
pub mod quadro;
pub mod usbfs;

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};

    use coldplate_proto::aquaero as a;

    use super::*;

    fn plain_file(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("coldplate-{name}-{}", std::process::id()));
        File::create(&path).unwrap();
        path
    }

    fn sent(name: &str, send: impl FnOnce(&Path)) -> Vec<u8> {
        let path = plain_file(name);
        send(&path);
        let sent = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        sent
    }

    #[test]
    fn the_save_and_the_volume_reset_go_out_whole_as_output_reports() {
        let octo = sent("octo-save", |path| {
            octo::Octo::open_read_write(path).unwrap().save().unwrap();
        });
        let save = [0x02, 0, 0, 0, 0x02, 0, 0, 0, 0, 0x34, 0xc6];
        let reset = [0x02, 0, 0, 0, 0x64, 0, 0, 0, 0, 0x3c, 0xce];
        assert_eq!(octo, save);
        let high_flow = sent("highflow-save", |path| {
            highflow::HighFlow::open_read_write(path)
                .unwrap()
                .save()
                .unwrap();
        });
        assert_eq!(high_flow, save);
        let volume = sent("highflow-reset", |path| {
            highflow::HighFlow::open_read_write(path)
                .unwrap()
                .reset_volume()
                .unwrap();
        });
        assert_eq!(volume, reset);
    }

    #[test]
    fn an_aquaero_whose_report_descriptor_cannot_be_checked_is_sent_nothing() {
        let aquaero = sent("aquaero", |path| {
            let mut aquaero = aquaero::Aquaero::open_read_write(path).unwrap();
            let mut report = [0x5a; a::SETTINGS_REPORT_LEN];
            report[0] = a::SETTINGS_REPORT_ID;
            report[1..3].copy_from_slice(&a::STRUCTURE_VERSION.to_be_bytes());
            for offset in [539, 559, 579, 599] {
                report[offset] = 0;
            }
            let before = a::Settings::from_report(&report).unwrap();
            let status = a::Status {
                structure: a::STRUCTURE_VERSION,
                firmware: 2104,
                hardware: 6000,
            };
            let change = aquaero::FanChange::Mode {
                index: 0,
                mode: a::OutputMode::Pwm,
            };
            let error = aquaero
                .change_fan(status, &before, change, |_| Ok(()), |_| Ok(()))
                .unwrap_err();
            assert!(!error.starts_with(&aquaero::change_unconfirmed()));
        });
        assert!(aquaero.is_empty());
    }
}
