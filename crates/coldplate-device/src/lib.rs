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
    use std::time::Duration;

    use coldplate_proto::{aquaero as a, highflow as hf, octo as o};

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
        assert_eq!(octo, o::SAVE_REPORT);
        let high_flow = sent("highflow-save", |path| {
            let mut high_flow = highflow::HighFlow::open_read_write(path).unwrap();
            high_flow.save().unwrap();
            high_flow.reset_volume().unwrap();
        });
        assert_eq!(
            high_flow,
            [hf::SAVE_REPORT, hf::VOLUME_RESET_REPORT].concat()
        );
    }

    #[test]
    fn an_aquaero_whose_report_descriptor_cannot_be_checked_is_sent_nothing() {
        let aquaero = sent("aquaero", |path| {
            let mut aquaero = aquaero::Aquaero::open_read_write(path).unwrap();
            let refused = |result| matches!(result, Err(aquaero::Error::Settings(_)));
            assert!(refused(aquaero.set_speed(
                0,
                a::FanSpeed::Auto,
                Duration::ZERO
            )));
            let mut settings = vec![0u8; a::SETTINGS_REPORT_LEN];
            settings[0] = a::SETTINGS_REPORT_ID;
            let settings = a::Settings::from_report(&settings).unwrap();
            assert!(matches!(
                aquaero.write_settings(&settings, true, Duration::ZERO),
                Err(aquaero::Error::NotSent(reason)) if matches!(*reason, aquaero::Error::Settings(_))
            ));
        });
        assert!(aquaero.is_empty());
    }
}
