#![warn(clippy::unwrap_used, clippy::expect_used)]

pub mod aquaero;
pub mod d5next;
pub mod farbwerk360;
pub mod hidraw;
pub mod highflow;
pub mod leakshield;
pub mod octo;
pub mod quadro;
pub mod usbfs;

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::{
        aquaero as a, farbwerk360 as f360, highflow as hf, octo as o, quadro as q,
    };

    use super::*;

    fn plain_file(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("coldplate-{name}-{}", std::process::id()));
        File::create(&path).unwrap();
        path
    }

    fn report(id: u8, len: usize, structure: u8) -> Vec<u8> {
        let mut report = vec![0u8; len];
        report[0] = id;
        report[2] = structure;
        seal_report(&mut report);
        report
    }

    fn sent(name: &str, send: impl FnOnce(&Path)) -> Vec<u8> {
        let path = plain_file(name);
        send(&path);
        let sent = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        sent
    }

    #[test]
    fn settings_and_names_that_do_not_reach_the_device_are_an_error() {
        let path = plain_file("refused");
        let octo = octo::Octo::open_read_write(&path).unwrap();
        let settings = report(o::SETTINGS_REPORT_ID, o::SETTINGS_REPORT_LEN, 2);
        let settings = o::Settings::from_report(&settings).unwrap();
        assert!(matches!(
            octo.write_settings(&settings),
            Err(octo::Error::Io(_))
        ));
        let names = report(o::NAMES_REPORT_ID, o::NAMES_REPORT_LEN, 0);
        let names = o::Names::from_report(&names).unwrap();
        assert!(matches!(octo.write_names(&names), Err(octo::Error::Io(_))));
        drop(octo);

        let quadro = quadro::Quadro::open_read_write(&path).unwrap();
        let settings = report(q::SETTINGS_REPORT_ID, q::SETTINGS_REPORT_LEN, 3);
        let settings = q::Settings::from_report(&settings).unwrap();
        assert!(matches!(
            quadro.write_settings(&settings),
            Err(quadro::Error::Io(_))
        ));
        let names = report(q::NAMES_REPORT_ID, q::NAMES_REPORT_LEN, 3);
        let names = q::Names::from_report(&names).unwrap();
        assert!(matches!(
            quadro.write_names(&names),
            Err(quadro::Error::Io(_))
        ));
        assert!(matches!(quadro.save(), Err(quadro::Error::Io(_))));
        drop(quadro);

        let high_flow = highflow::HighFlow::open_read_write(&path).unwrap();
        let settings = report(hf::SETTINGS_REPORT_ID, hf::SETTINGS_REPORT_LEN, 1);
        let settings = hf::Settings::from_report(&settings).unwrap();
        assert!(matches!(
            high_flow.write_settings(&settings),
            Err(highflow::Error::Io(_))
        ));
        let names = report(hf::NAMES_REPORT_ID, hf::NAMES_REPORT_LEN, 0);
        let names = hf::Names::from_report(&names).unwrap();
        assert!(matches!(
            high_flow.write_names(&names),
            Err(highflow::Error::Io(_))
        ));
        drop(high_flow);

        let farbwerk = farbwerk360::Farbwerk360::open_read_write(&path).unwrap();
        let settings = report(f360::SETTINGS_REPORT_ID, f360::SETTINGS_REPORT_LEN, 1);
        let settings = f360::Settings::from_report(&settings).unwrap();
        assert!(matches!(
            farbwerk.write_settings(&settings),
            Err(farbwerk360::Error::Io(_))
        ));
        fs::remove_file(&path).unwrap();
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
        let farbwerk = sent("farbwerk-save", |path| {
            let mut farbwerk = farbwerk360::Farbwerk360::open_read_write(path).unwrap();
            farbwerk.save().unwrap();
        });
        assert_eq!(farbwerk, f360::SAVE_REPORT);
    }

    #[test]
    fn an_aquaero_whose_report_descriptor_cannot_be_checked_is_sent_nothing() {
        let aquaero = sent("aquaero", |path| {
            let mut aquaero = aquaero::Aquaero::open_read_write(path).unwrap();
            let refused = |result| matches!(result, Err(aquaero::Error::Settings(_)));
            assert!(refused(aquaero.check_writable()));
            assert!(refused(aquaero.set_speed(
                0,
                a::FanSpeed::Auto,
                Duration::ZERO
            )));
            let mut settings = vec![0u8; a::SETTINGS_REPORT_LEN];
            settings[0] = a::SETTINGS_REPORT_ID;
            let settings = a::Settings::from_report(&settings).unwrap();
            for save in [true, false] {
                assert!(matches!(
                    aquaero.write_settings(&settings, save, Duration::ZERO),
                    Err(aquaero::Error::NotSent(reason)) if matches!(*reason, aquaero::Error::Settings(_))
                ));
            }
        });
        assert!(aquaero.is_empty());
    }
}
