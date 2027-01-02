use std::path::Path;
use std::{fs, io};

use coldplate_device::aquaero::Aquaero;
use coldplate_ipc::SettingChange;
use coldplate_proto::aquaero::{SETTINGS_REPORT_LEN, Setting, Settings, Status};

use super::{
    ASSIGNMENTS, CONTROLLERS, History, MODES, POINTS, PRESETS, SOFTWARE, SOURCES, STARTS, TARGETS,
    load, not_kept, uncertain,
};

const CHANGES: History<Settings> = History {
    pending: "change.pending",
    confirmed: "change.bin",
    reverse: |before, current, _| current.leads_back_to(before).then(|| before.clone()),
};

/// The changes since the last save, which one undo takes back together.
#[derive(Clone, Default)]
pub(in crate::aquaero) struct Step(pub(in crate::aquaero) Option<Settings>);

impl Step {
    /// The same step with a change that starts from `before`.
    pub fn with(self, before: &Settings) -> Self {
        Self(self.0.or_else(|| Some(before.clone())))
    }
}

/// Every kept pair, the ones of the list first.
const KINDS: [(&str, &str); 10] = [
    (CHANGES.pending, CHANGES.confirmed),
    (MODES.pending, MODES.confirmed),
    (ASSIGNMENTS.pending, ASSIGNMENTS.confirmed),
    (CONTROLLERS.pending, CONTROLLERS.confirmed),
    (PRESETS.pending, PRESETS.confirmed),
    (TARGETS.pending, TARGETS.confirmed),
    (POINTS.pending, POINTS.confirmed),
    (SOFTWARE.pending, SOFTWARE.confirmed),
    (STARTS.pending, STARTS.confirmed),
    (SOURCES.pending, SOURCES.confirmed),
];

/// Ends every undo before a profile is loaded: they belong to the settings it replaces.
pub(in crate::aquaero) fn forget_changes(dir: &Path) -> io::Result<()> {
    for file in KINDS.into_iter().flat_map(<[_; 2]>::from) {
        match fs::remove_file(dir.join(file)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    match fs::File::open(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        folder => folder?.sync_all(),
    }
}

/// The settings one undo brings back: those before the latest change, also of an older window.
pub(in crate::aquaero) fn previous_settings(
    dir: &Path,
    current: &Settings,
    status: Status,
) -> Option<Settings> {
    KINDS
        .into_iter()
        .flat_map(<[_; 2]>::from)
        .filter_map(|file| {
            let path = dir.join(file);
            let pair = load(&path, 2 * SETTINGS_REPORT_LEN).ok()?;
            let before = CHANGES.undo(&pair, current, status)?;
            Some((fs::metadata(path).ok()?.modified().ok()?, before))
        })
        .reduce(|latest, other| if other.0 > latest.0 { other } else { latest })
        .map(|(_, before)| before)
}

struct Plan {
    after: Settings,
    inputs: Vec<usize>,
    first: Settings,
    step: Step,
}

fn plan(
    dir: &Path,
    status: Status,
    before: &Settings,
    changes: &[SettingChange],
    step: Step,
) -> Result<Plan, String> {
    let model = status.writable_model().map_err(|e| e.to_string())?;
    let changes = changes
        .iter()
        .map(|change| Ok((change.name.parse()?, change.value)))
        .collect::<Result<Vec<(Setting, i32)>, coldplate_proto::octo::UnknownSetting>>()
        .map_err(|e| e.to_string())?;
    let undo = previous_settings(dir, before, status).filter(|previous| {
        let back = before.differences(previous);
        back.len() == changes.len() && back.iter().all(|change| changes.contains(change))
    });
    let needed = |after: &Settings| -> Vec<usize> {
        let sources = before.sources_needed(after);
        sources.into_iter().map(usize::from).collect()
    };
    Ok(if let Some(after) = undo {
        // These bytes were on this aquaero before, so today's limits do not count.
        Plan {
            inputs: needed(&after),
            after,
            first: before.clone(),
            step: Step::default(),
        }
    } else {
        let after = before
            .with_changes(model, &changes)
            .map_err(|e| e.to_string())?;
        let inputs = needed(&after);
        let step = step.with(before);
        Plan {
            after,
            inputs,
            first: step.0.clone().unwrap_or_else(|| before.clone()),
            step,
        }
    })
}

/// `None` when the aquaero already has these settings and nothing was sent.
pub(in crate::aquaero) fn change_list(
    device: &mut Aquaero,
    status: Status,
    before: &Settings,
    changes: &[SettingChange],
    dir: &Path,
    step: Step,
    check: impl Fn(Option<usize>, bool) -> Result<(), String>,
) -> Result<Option<(Settings, Step)>, String> {
    let plan = plan(dir, status, before, changes, step)?;
    if plan.after == *before {
        return Ok(None);
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to write a list of aquaero settings"
    )]
    let stored = device.change_settings(
        status,
        before,
        &plan.after,
        &plan.inputs,
        |after| {
            CHANGES
                .keep_from(dir, &plan.first, before, after, status)
                .map_err(|error| not_kept(&error))
        },
        check,
    )?;
    CHANGES
        .confirm(dir)
        .map_err(|error| format!("{} {error}", uncertain()))?;
    Ok(Some((stored, plan.step)))
}

#[cfg(test)]
mod tests {
    use super::super::folder;
    use coldplate_proto::aquaero::OutputMode;

    use super::super::tests::reports;
    use super::*;

    fn list(changes: &[(&str, i32)]) -> Vec<SettingChange> {
        changes
            .iter()
            .map(|&(name, value)| SettingChange {
                name: name.into(),
                value,
            })
            .collect()
    }

    fn back(from: &Settings, to: &Settings) -> Vec<SettingChange> {
        from.differences(to)
            .into_iter()
            .map(|(setting, value)| SettingChange {
                name: setting.to_string(),
                value,
            })
            .collect()
    }

    struct Bench {
        status: Status,
        root: tempfile::TempDir,
        now: Settings,
        step: Step,
    }

    impl Bench {
        fn new(hardware: u16) -> Self {
            let (status, now, _) = reports(hardware, 3);
            Self {
                status,
                root: tempfile::tempdir().unwrap(),
                now,
                step: Step::default(),
            }
        }

        fn dir(&self) -> std::path::PathBuf {
            folder(self.root.path(), "demo", self.status)
        }

        fn plan(&self, changes: &[SettingChange]) -> Result<Plan, String> {
            plan(
                &self.dir(),
                self.status,
                &self.now,
                changes,
                self.step.clone(),
            )
        }

        fn write(&mut self, changes: &[SettingChange]) {
            let plan = self.plan(changes).unwrap();
            let dir = self.dir();
            CHANGES
                .keep_from(&dir, &plan.first, &self.now, &plan.after, self.status)
                .unwrap();
            CHANGES.confirm(&dir).unwrap();
            (self.now, self.step) = (plan.after, plan.step);
        }

        fn previous(&self) -> Option<Settings> {
            previous_settings(&self.dir(), &self.now, self.status)
        }
    }

    #[test]
    fn one_undo_takes_back_everything_since_the_last_save_and_can_be_undone_once() {
        for hardware in [5600, 6000] {
            let mut bench = Bench::new(hardware);
            let first = bench.now.clone();
            assert!(bench.previous().is_none());
            bench.write(&list(&[("preset1.power", 5000)]));
            bench.write(&list(&[
                ("preset1.power", 6000),
                ("target2.temperature", 3000),
            ]));
            let last = bench.now.clone();
            assert_eq!(bench.previous(), Some(first.clone()));

            bench.write(&back(&last, &first));
            assert_eq!(bench.now, first);
            assert_eq!(bench.previous(), Some(last.clone()));
            bench.write(&back(&first, &last));
            assert_eq!(bench.now, last);

            bench.step = Step::default();
            bench.write(&list(&[("preset3.power", 7000)]));
            assert_eq!(bench.previous(), Some(last));
        }
    }

    #[test]
    fn an_undo_brings_back_every_byte_even_outside_todays_limits() {
        let mut bench = Bench::new(6000);
        let mut bytes = bench.now.as_report().to_vec();
        bytes[0x17A..0x17C].copy_from_slice(&3600u16.to_be_bytes());
        bench.now = Settings::from_report(&bytes).unwrap();
        let first = bench.now.clone();
        bench.write(&list(&[("software1.timeout", 60), ("keys.disabled", 1)]));
        let last = bench.now.clone();
        let undo = back(&last, &first);
        assert_eq!(
            undo,
            list(&[("software1.timeout", 3600), ("keys.disabled", 0)])
        );
        assert_eq!(bench.plan(&undo).unwrap().after.as_report(), bytes);
        let mut more = undo.clone();
        more.extend(list(&[("preset1.power", 1)]));
        for other in [&undo[..1], &more[..]] {
            assert!(bench.plan(other).is_err());
        }
        bench.now = bench
            .now
            .with_changes(
                bench.status.writable_model().unwrap(),
                &[("preset9.power".parse().unwrap(), 1)],
            )
            .unwrap();
        assert!(bench.previous().is_none());
        assert!(bench.plan(&undo).is_err());
    }

    #[test]
    fn a_deleted_alarm_comes_back_with_a_source_nobody_can_choose() {
        use coldplate_ipc::aquaero::AlarmKind;
        for (kind, start) in [(AlarmKind::FillLevel, 0x8C2), (AlarmKind::Pump, 0x8B2)] {
            let mut bench = Bench::new(6000);
            let mut report = bench.now.as_report().to_vec();
            report[start..start + 3].copy_from_slice(&[0, 0x91, 0]);
            bench.now = Settings::from_report(&report).unwrap();
            let first = bench.now.clone();
            let removal: Vec<_> = (kind.removal(1).into_iter())
                .map(|(setting, value)| SettingChange {
                    name: setting.to_string(),
                    value,
                })
                .collect();
            bench.write(&removal);
            assert_eq!(
                bench.now.as_report()[start..start + 3],
                [0xFF, 0xFF, 1],
                "{kind:?}"
            );
            bench.write(&back(&bench.now.clone(), &first));
            assert_eq!(bench.now, first, "{kind:?}");
        }
    }

    #[test]
    fn a_change_of_an_older_window_can_be_taken_back_too() {
        for hardware in [5600, 6000] {
            let (status, before, after) = reports(hardware, 3);
            let mut bench = Bench::new(hardware);
            MODES.keep(&bench.dir(), &before, &after, status).unwrap();
            bench.now = after.clone();
            assert_eq!(bench.previous(), Some(before.clone()));
            MODES.confirm(&bench.dir()).unwrap();
            assert_eq!(bench.previous(), Some(before.clone()));
            bench.write(&back(&after, &before));
            assert_eq!(bench.now, before);
            assert_eq!(bench.previous(), Some(after));
        }
    }

    #[test]
    fn the_latest_change_is_taken_back_first_whichever_window_made_it() {
        let mut bench = Bench::new(6000);
        let model = bench.status.model().unwrap();
        bench.write(&list(&[("preset1.power", 5000)]));
        let (listed, status, dir) = (bench.now.clone(), bench.status, bench.dir());
        let single = listed.with_modes(&[(3, OutputMode::Pwm)], model).unwrap();
        for (from, to) in [(&listed, &single), (&single, &listed)] {
            std::thread::sleep(std::time::Duration::from_millis(20));
            MODES.keep(&dir, from, to, status).unwrap();
            MODES.confirm(&dir).unwrap();
            bench.now = to.clone();
            assert_eq!(bench.previous().as_ref(), Some(from));
        }
    }

    #[test]
    fn taking_back_one_value_by_hand_leaves_the_byte_for_unlocked_keys_alone() {
        let mut bench = Bench::new(6000);
        let first = bench.now.clone();
        bench.write(&list(&[("preset1.power", 5000), ("keys.disabled", 1)]));
        bench.write(&list(&[("keys.disabled", 0)]));
        let plan = bench.plan(&list(&[("preset1.power", 0)])).unwrap();
        assert_eq!(plan.after.as_report()[0x10], 1);
        let undo = back(&bench.now, &first);
        assert_eq!(undo, list(&[("preset1.power", 0), ("keys.disabled", 0)]));
        assert_eq!(bench.plan(&undo).unwrap().after, first);
    }

    #[test]
    fn a_profile_load_ends_every_undo_and_keeps_the_first_settings_ever_seen() {
        let mut bench = Bench::new(6000);
        forget_changes(&bench.dir()).unwrap();
        let (status, dir, first) = (bench.status, bench.dir(), bench.now.clone());
        bench.write(&list(&[("preset1.power", 5000)]));
        for kind in [&MODES.pending, &MODES.confirmed, &CHANGES.pending] {
            fs::copy(dir.join("change.bin"), dir.join(kind)).unwrap();
        }
        assert_eq!(bench.previous(), Some(first.clone()));
        forget_changes(&dir).unwrap();
        assert!(bench.previous().is_none());
        assert!(MODES.previous(&dir, &bench.now, status).is_none());
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|f| f.unwrap().file_name())
            .collect();
        assert_eq!(left, ["original.bin"]);
        assert_eq!(
            fs::read(dir.join("original.bin")).unwrap(),
            first.as_report()
        );
    }

    #[test]
    fn a_kept_pair_with_a_foreign_byte_offers_no_undo() {
        let mut bench = Bench::new(6000);
        bench.write(&list(&[("preset1.power", 5000)]));
        let path = bench.dir().join("change.bin");
        let mut pair = std::fs::read(&path).unwrap();
        pair[0xA8E] ^= 1;
        std::fs::write(&path, pair).unwrap();
        assert!(bench.previous().is_none());
    }

    #[test]
    fn a_list_is_refused_as_a_whole_and_names_the_sources_that_need_a_reading() {
        let bench = Bench::new(6000);
        let wrong = [
            list(&[("preset1.power", 5000), ("preset1.colour", 1)]),
            list(&[("preset1.power", 5000), ("preset1.power", 5000)]),
            list(&[("preset1.power", 5000), ("preset2.power", 10_001)]),
        ];
        for changes in wrong {
            assert!(bench.plan(&changes).is_err());
        }
        let mut newer = Bench::new(6000);
        newer.status.firmware = 2105;
        assert!(newer.plan(&list(&[("preset1.power", 5000)])).is_ok());
        assert_eq!(bench.plan(&[]).unwrap().after, bench.now);
        let same = list(&[("preset1.power", 0), ("curve1.source", 0)]);
        let plan = bench.plan(&same).unwrap();
        assert_eq!((plan.after, plan.inputs), (bench.now.clone(), vec![]));
        let sources = list(&[
            ("curve1.source", 0x2C),
            ("target8.source", 0xFFFF),
            ("virtual1.source2", 7),
            ("fan1.source", 0x41),
            ("target2.source", 9),
        ]);
        assert_eq!(bench.plan(&sources).unwrap().inputs, [7, 9, 0x2C]);
    }

    #[test]
    fn an_output_may_follow_a_controller_without_a_source_and_undo_works() {
        let mut bench = Bench::new(6000);
        bench.write(&list(&[
            ("curve3.source", 0xFFFF),
            ("curve4.source", 5),
            ("two-point9.source", 6),
            ("fan2.source", 0x5B),
            ("relay.source", 0x50),
        ]));
        for free in [
            ("fan1.source", 0x5A),
            ("power2.source", 0x5A),
            ("curve4.source", 0xFFFF),
            ("two-point9.source", 0xFFFF),
        ] {
            let before = bench.now.clone();
            bench.step = Step::default();
            assert!(
                bench.plan(&list(&[free])).unwrap().inputs.is_empty(),
                "{free:?}"
            );
            bench.write(&list(&[free]));
            bench.write(&back(&bench.now, &before));
            assert_eq!(bench.now, before, "{free:?}");
        }
        let gone = list(&[("fan2.source", 0xFFFF), ("curve4.source", 0xFFFF)]);
        assert!(bench.plan(&gone).unwrap().inputs.is_empty());
        let moved = list(&[("fan1.source", 0x5B)]);
        assert_eq!(bench.plan(&moved).unwrap().inputs, [5]);

        let mut bytes = bench.now.as_report().to_vec();
        bytes[0x6E8..0x6EA].fill(0xFF);
        bench.now = Settings::from_report(&bytes).unwrap();
        for free in [
            ("fan2.boost-power", 5000),
            ("fan2.source", 0xFFFF),
            ("fan2.source", 0x5C),
            ("fan2.source", 0x50),
        ] {
            assert!(bench.plan(&list(&[free])).is_ok(), "{free:?}");
        }
    }

    #[test]
    fn a_deleted_log_source_and_the_key_lock_come_back_byte_for_byte() {
        let mut bench = Bench::new(6000);
        let mut bytes = bench.now.as_report().to_vec();
        bytes[0x7A5..0x7A7].copy_from_slice(&0x9Cu16.to_be_bytes());
        for off in [0, 1, 0x40] {
            bytes[0x10] = off;
            bench.now = Settings::from_report(&bytes).unwrap();
            bench.step = Step::default();
            let first = bench.now.clone();
            bench.write(&list(&[("log13.source", 0xFFFF), ("keys.disabled", 1)]));
            bench.write(&back(&bench.now, &first));
            assert_eq!(bench.now.as_report(), bytes);
        }
    }
}
