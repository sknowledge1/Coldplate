#![warn(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;

pub mod ampinel;
pub mod aquaero;
pub mod aquaero4;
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

thread_local! {
    static PROGRESS: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

pub fn with_request_progress(progress: impl Fn() + 'static, work: impl FnOnce()) {
    struct Restore(Option<Box<dyn Fn()>>);

    impl Drop for Restore {
        fn drop(&mut self) {
            PROGRESS.replace(self.0.take());
        }
    }

    let _restore = Restore(PROGRESS.replace(Some(Box::new(progress))));
    work();
}

pub fn completed<T>(request: std::io::Result<T>) -> std::io::Result<T> {
    if request.as_ref().is_err_and(hidraw::sent_nothing) {
        return request;
    }
    PROGRESS.with_borrow(|progress| {
        if let Some(progress) = progress {
            progress();
        }
    });
    request
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};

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

    type Held = Box<dyn std::any::Any>;
    type Direct = fn(&Path) -> std::io::Result<Held>;
    type Open = fn(&Path, bool) -> std::io::Result<Held>;
    type Opener = Box<dyn Fn(&Path) -> std::io::Result<Held>>;

    fn writers() -> [(&'static str, Direct, Open); 6] {
        [
            (
                "OCTO",
                |p| Ok(Box::new(octo::Octo::open_read_write(p)?)),
                |p, w| Ok(Box::new(octo::Octo::open_for_service(p, w)?)),
            ),
            (
                "QUADRO",
                |p| Ok(Box::new(quadro::Quadro::open_read_write(p)?)),
                |p, w| Ok(Box::new(quadro::Quadro::open_for_service(p, w)?)),
            ),
            (
                "high flow NEXT",
                |p| Ok(Box::new(highflow::HighFlow::open_read_write(p)?)),
                |p, w| Ok(Box::new(highflow::HighFlow::open_for_service(p, w)?)),
            ),
            (
                "farbwerk 360",
                |p| Ok(Box::new(farbwerk360::Farbwerk360::open_read_write(p)?)),
                |p, w| Ok(Box::new(farbwerk360::Farbwerk360::open_for_service(p, w)?)),
            ),
            (
                "aquaero",
                |p| Ok(Box::new(aquaero::Aquaero::open_read_write(p)?)),
                |p, w| Ok(Box::new(aquaero::Aquaero::open_for_service(p, w)?)),
            ),
            (
                "D5 NEXT",
                |p| Ok(Box::new(d5next::D5Next::open_read_write(p)?)),
                |p, w| Ok(Box::new(d5next::D5Next::open_for_service(p, w)?)),
            ),
        ]
    }

    fn monitors() -> [Direct; 3] {
        [
            |p| Ok(Box::new(quadro::Monitor::open(p)?)),
            |p| Ok(Box::new(aquaero::AquaeroListener::open(p)?)),
            |p| {
                let hid = hidraw::Hidraw::open_read_only_nonblocking(p)?;
                hid.reserve()?;
                Ok(Box::new(hid))
            },
        ]
    }

    fn held_by(result: std::io::Result<Held>) -> Option<hidraw::HeldByColdplate> {
        result.err().and_then(|error| hidraw::held_by(&error))
    }

    #[test]
    fn a_direct_write_is_refused_while_the_service_monitors_reads_or_writes_the_device() {
        let path = plain_file("reserved-by-service");
        for (name, direct, service) in writers() {
            let uses: Vec<Opener> = [false, true]
                .map(|write| Box::new(move |p: &Path| service(p, write)) as Box<_>)
                .into_iter()
                .chain(monitors().map(|monitor| Box::new(monitor) as Box<_>))
                .collect();
            for open in uses {
                let using = open(&path).unwrap();
                assert_eq!(
                    held_by(direct(&path)),
                    Some(hidraw::HeldByColdplate::Service),
                    "{name}"
                );
                drop(using);
                drop(direct(&path).unwrap());
            }
        }
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_service_neither_monitors_nor_writes_a_device_a_direct_writer_holds() {
        let path = plain_file("held-directly");
        for (name, direct, service) in writers() {
            let held = direct(&path).unwrap();
            for write in [false, true] {
                assert_eq!(
                    held_by(service(&path, write)),
                    Some(hidraw::HeldByColdplate::DirectWrite),
                    "{name}"
                );
            }
            for monitor in monitors() {
                assert_eq!(
                    held_by(monitor(&path)),
                    Some(hidraw::HeldByColdplate::DirectWrite)
                );
            }
            assert_eq!(
                held_by(direct(&path)),
                Some(hidraw::HeldByColdplate::DirectWrite)
            );
            drop(held);
            drop(service(&path, true).unwrap());
        }
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_services_own_write_goes_out_beside_its_own_reservation() {
        let octo = sent("octo-service-save", |path| {
            let monitor = monitors()[2](path).unwrap();
            let reading = octo::Octo::open_for_service(path, false).unwrap();
            let mut port = octo::Octo::open_for_service(path, true).unwrap();
            port.save().unwrap();
            drop((monitor, reading));
        });
        assert_eq!(octo, o::SAVE_REPORT);
        let high_flow = sent("highflow-service-save", |path| {
            let monitor = monitors()[2](path).unwrap();
            let mut job = highflow::HighFlow::open_for_service(path, true).unwrap();
            job.save().unwrap();
            drop(monitor);
        });
        assert_eq!(high_flow, hf::SAVE_REPORT);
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
                .change_fan(status, &before, change, |_| Ok(()), |_, _| Ok(()))
                .unwrap_err();
            assert!(!error.starts_with(&aquaero::change_unconfirmed()));
        });
        assert!(aquaero.is_empty());
    }
}
