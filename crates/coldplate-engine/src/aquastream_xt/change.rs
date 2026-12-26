use std::path::{Path, PathBuf};
use std::sync::Weak;
use std::sync::mpsc::SyncSender;

use coldplate_device::aquastream_xt::{self, Failure, Port, Writer};
use coldplate_device::hidraw::Found;
use coldplate_ipc::aquastream_xt::{confirm, keep, offers};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquastream_xt::{Settings, Status};

use crate::feature_status::Task;

pub(super) type Answer = Result<(Vec<u8>, (Option<u8>, Option<u8>)), Failure>;

pub(super) fn read(dir: PathBuf, reply: SyncSender<Answer>) -> Task<Status> {
    Box::new(move |device| {
        let answer = device
            .and_then(|device| device.read_settings())
            .and_then(|bytes| {
                let settings = Settings::parse(&bytes).map_err(|error| error.to_string())?;
                Ok((bytes, offers(&dir, &settings)))
            })
            .map_err(Failure::Refused);
        let _ = reply.send(answer);
    })
}

pub(super) fn write(
    found: Found,
    dir: PathBuf,
    reviewed: Settings,
    after: Settings,
    awake: Weak<()>,
    reply: SyncSender<Answer>,
) -> Task<Status> {
    Box::new(move |device| {
        let answer = device.map_err(Failure::Refused).and_then(|_| {
            let mut writer = Writer::open(&found, coldplate_ipc::udev::how_to_install_briefly)
                .map_err(Failure::Refused)?;
            change(&mut writer, &dir, &reviewed, &after, &awake)
        });
        let _ = reply.send(answer);
    })
}

#[cfg(clippy)]
#[expect(
    clippy::disallowed_methods,
    reason = "names the raw write once, so its entry in clippy.toml has to fit; only apply may call it"
)]
const _: fn(&mut (dyn Port + 'static), &[u8]) -> Result<(), String> = <dyn Port>::send;

fn change(
    port: &mut dyn Port,
    dir: &Path,
    reviewed: &Settings,
    after: &Settings,
    awake: &Weak<()>,
) -> Answer {
    let mut kept = |before: &Settings, after: &Settings| {
        if awake.strong_count() == 0 {
            return Err(tr(
                "The aquastream XT connection changed before the write. Nothing was written. Read it again.",
            ));
        }
        keep(dir, before, after).map_err(|error| {
            trf(
                "Could not back up the aquastream XT settings. Nothing was written. {0}",
                &[&error],
            )
        })
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to write an aquastream XT: apply reads fresh, compares with the review and keeps the pair first"
    )]
    aquastream_xt::apply(port, reviewed, after, &mut kept)?;
    confirm(dir)
        .map_err(|e| Failure::Unconfirmed(format!("{} {e}", aquastream_xt::unconfirmed())))?;
    Ok((after.report().to_vec(), offers(dir, after)))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use coldplate_ipc::aquastream_xt::{Edit, folder};

    use super::*;

    const CAPTURE: [u8; 52] = [
        0x06, 0x0a, 0x00, 0x04, 0x00, 0x02, 0x08, 0x08, 0xda, 0x29, 0x70, 0x05, 0x03, 0x00, 0x10,
        0x04, 0x96, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x12, 0xc0, 0x12, 0x01, 0xff, 0x64, 0x00,
        0x02, 0xac, 0x0d, 0x64, 0x00, 0x64, 0x00, 0x64, 0x00, 0x60, 0x09, 0x04, 0x10, 0x4c, 0xff,
        0x00, 0x00, 0x83, 0x32, 0x4c, 0x1d, 0x00,
    ];

    struct Pump {
        held: Vec<u8>,
        sent: Vec<Vec<u8>>,
    }

    impl Pump {
        fn new(held: &[u8]) -> Self {
            Self {
                held: held.to_vec(),
                sent: Vec::new(),
            }
        }

        fn settings(&self) -> Settings {
            Settings::parse(&self.held).unwrap()
        }
    }

    impl Port for Pump {
        fn read(&mut self) -> Result<Settings, String> {
            Ok(self.settings())
        }

        fn send(&mut self, report: &[u8]) -> Result<(), String> {
            self.sent.push(report.to_vec());
            if report[0] == 0x06 {
                self.held = report.to_vec();
            }
            Ok(())
        }
    }

    #[test]
    fn undo_after_a_service_restart_restores_the_original_report_byte_for_byte() {
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "12345-00000");
        let awake = Arc::new(());
        let mut pump = Pump::new(&CAPTURE);
        let reviewed = pump.settings();
        let after = Edit::FanPower {
            read: 1,
            percent: 40,
        }
        .after(&reviewed, &dir)
        .unwrap();
        let (report, undo) =
            change(&mut pump, &dir, &reviewed, &after, &Arc::downgrade(&awake)).unwrap();
        let mut written = CAPTURE.to_vec();
        written[0x1B] = 0x66;
        assert_eq!(pump.sent, vec![written.clone(), vec![2, 5, 0, 0]]);
        assert_eq!(report, written);
        assert_eq!(undo, (Some(0xFF), None));
        assert_eq!(
            std::fs::read(dir.join("original.bin")).unwrap(),
            CAPTURE.to_vec()
        );
        assert!(!dir.join("fan.pending").exists());

        let restarted = pump.settings();
        let back = Edit::Undo { read: 7 }.after(&restarted, &dir).unwrap();
        pump.sent.clear();
        let (report, undo) =
            change(&mut pump, &dir, &restarted, &back, &Arc::downgrade(&awake)).unwrap();
        assert_eq!(pump.sent, vec![CAPTURE.to_vec(), vec![2, 5, 0, 0]]);
        assert_eq!(pump.held, CAPTURE);
        assert_eq!(report, CAPTURE);
        assert_eq!(undo, (Some(0x66), None));
        assert_eq!(
            std::fs::read(dir.join("original.bin")).unwrap(),
            CAPTURE.to_vec()
        );
    }

    #[test]
    fn the_original_report_goes_back_byte_for_byte_after_two_changes() {
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "12345-00000");
        let live = Arc::new(());
        let awake = Arc::downgrade(&live);
        let mut pump = Pump::new(&CAPTURE);
        for percent in [40, 20] {
            let reviewed = pump.settings();
            let after = Edit::FanPower { read: 1, percent }
                .after(&reviewed, &dir)
                .unwrap();
            let (_, offered) = change(&mut pump, &dir, &reviewed, &after, &awake).unwrap();
            let expected = if percent == 40 {
                (Some(0xFF), None)
            } else {
                (Some(0x66), Some(0xFF))
            };
            assert_eq!(offered, expected);
        }
        assert_eq!(pump.held[0x1B], 0x33);

        let mut elsewhere = pump.held.clone();
        elsewhere[0x08] = 0x10;
        let elsewhere = Settings::parse(&elsewhere).unwrap();
        assert!(Edit::Original { read: 3 }.after(&elsewhere, &dir).is_err());

        let current = pump.settings();
        let back = Edit::Original { read: 3 }.after(&current, &dir).unwrap();
        pump.sent.clear();
        let (report, offered) = change(&mut pump, &dir, &current, &back, &awake).unwrap();
        assert_eq!(pump.sent, vec![CAPTURE.to_vec(), vec![2, 5, 0, 0]]);
        assert_eq!(report, CAPTURE);
        assert_eq!(offered, (Some(0x33), None));
        assert!(
            Edit::Original { read: 4 }
                .after(&pump.settings(), &dir)
                .is_err()
        );
    }

    #[test]
    fn a_second_interrupted_save_keeps_undo_for_the_report_on_the_pump() {
        for length in [51, 52, 66] {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path();
            let mut bytes = CAPTURE.to_vec();
            bytes.resize(length, 0x5a);
            let original = Settings::parse(&bytes).unwrap();
            let forty = original.with_fan_power(102).unwrap();
            let twenty = original.with_fan_power(51).unwrap();
            let sixty = original.with_fan_power(153).unwrap();

            keep(dir, &original, &forty).unwrap();
            confirm(dir).unwrap();
            keep(dir, &forty, &twenty).unwrap();
            assert_eq!(offers(dir, &twenty), (Some(102), Some(255)));
            keep(dir, &twenty, &sixty).unwrap();
            assert_eq!(offers(dir, &twenty), (Some(102), Some(255)));
            assert_eq!(offers(dir, &sixty), (Some(51), Some(255)));

            let mut pump = Pump::new(twenty.report());
            let current = pump.settings();
            let undo = Edit::Undo { read: 3 }.after(&current, dir).unwrap();
            let live = Arc::new(());
            change(&mut pump, dir, &current, &undo, &Arc::downgrade(&live)).unwrap();
            assert_eq!(pump.held, forty.report());
            assert_eq!(pump.sent, [forty.report().to_vec(), vec![2, 5, 0, 0]]);
            assert_eq!(offers(dir, &forty), (Some(51), Some(255)));
        }
    }

    #[test]
    fn failing_to_preserve_undo_stops_the_next_write() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let mut pump = Pump::new(&CAPTURE);
        let current = pump.settings();
        let before = current.with_fan_power(102).unwrap();
        let after = current.with_fan_power(51).unwrap();
        let live = Arc::new(());
        let awake = Arc::downgrade(&live);
        keep(dir, &before, &current).unwrap();
        let blocked = dir.join("fan.bin");
        std::fs::create_dir(&blocked).unwrap();
        assert!(matches!(
            change(&mut pump, dir, &current, &after, &awake),
            Err(Failure::Refused(_))
        ));
        assert!(pump.sent.is_empty());
        assert_eq!(offers(dir, &current), (Some(102), None));
        std::fs::remove_dir(blocked).unwrap();
        change(&mut pump, dir, &current, &after, &awake).unwrap();
        assert_eq!(offers(dir, &after), (Some(255), Some(102)));
    }

    #[test]
    fn restores_require_the_exact_power_offered_for_that_action() {
        for length in [51, 52, 66] {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path();
            let mut bytes = CAPTURE.to_vec();
            bytes.resize(length, 0x5a);
            let original = Settings::parse(&bytes).unwrap();
            let previous = original.with_fan_power(102).unwrap();
            let settings = original.with_fan_power(51).unwrap();
            keep(dir, &original, &previous).unwrap();
            confirm(dir).unwrap();
            keep(dir, &previous, &settings).unwrap();
            confirm(dir).unwrap();
            let (undo, original) = offers(dir, &settings);
            let review = super::super::Review {
                settings,
                undo,
                original,
            };

            for (edit, name, target) in [
                (Edit::Undo { read: 1 }, "fan.bin", 102),
                (Edit::Original { read: 1 }, "original.bin", 255),
            ] {
                let path = dir.join(name);
                let saved = std::fs::read(&path).unwrap();
                let mut changed = saved.clone();
                changed[0x1b] = 0;
                std::fs::write(&path, &changed).unwrap();
                assert!(review.after(edit, dir).is_err());
                assert_eq!(std::fs::read(&path).unwrap(), changed);
                std::fs::remove_file(&path).unwrap();
                assert!(review.after(edit, dir).is_err());
                let (undo, original) = offers(dir, &review.settings);
                let missing = super::super::Review {
                    settings: review.settings.clone(),
                    undo,
                    original,
                };
                std::fs::write(&path, &saved).unwrap();
                assert!(missing.after(edit, dir).is_err());
                assert_eq!(
                    review.after(edit, dir).unwrap(),
                    review.settings.with_fan_power(target).unwrap()
                );
                assert!(!dir.join("fan.pending").exists());
            }
        }
    }

    #[test]
    fn undo_is_refused_once_the_pump_holds_something_else() {
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "12345-00000");
        let awake = Arc::new(());
        let mut pump = Pump::new(&CAPTURE);
        let reviewed = pump.settings();
        let after = reviewed.with_fan_power(0x66).unwrap();
        change(&mut pump, &dir, &reviewed, &after, &Arc::downgrade(&awake)).unwrap();
        let mut elsewhere = pump.held.clone();
        elsewhere[0x1B] = 0x80;
        let elsewhere = Settings::parse(&elsewhere).unwrap();
        assert!(Edit::Undo { read: 2 }.after(&elsewhere, &dir).is_err());
        let other = folder(root.path(), "54321-00000");
        assert_ne!(other, dir);
        assert!(
            Edit::Undo { read: 2 }
                .after(&pump.settings(), &other)
                .is_err()
        );
    }

    #[test]
    fn sleep_before_the_write_sends_nothing_and_keeps_no_pair() {
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "12345-00000");
        let awake = Arc::new(());
        let gone = Arc::downgrade(&awake);
        drop(awake);
        let mut pump = Pump::new(&CAPTURE);
        let reviewed = pump.settings();
        let after = reviewed.with_fan_power(0x66).unwrap();
        assert!(matches!(
            change(&mut pump, &dir, &reviewed, &after, &gone),
            Err(Failure::Refused(_))
        ));
        assert!(pump.sent.is_empty());
        assert!(!dir.join("fan.pending").exists());
        assert!(Edit::Undo { read: 1 }.after(&reviewed, &dir).is_err());
    }
}
