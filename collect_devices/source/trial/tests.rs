use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::exec::{Desk, Progress, PumpTest, Report, Task, Unit, run};
use super::facts::{Facts, Role, Why};
use super::keep::{Choice, How, Keep, Kept, Login, Program, Restored, What, restore};
use super::plan::{Act, plan, pump_stop};
use super::readings::Turn;
use super::safety::{Heat, Order, Stop, judge};
use super::sim::{Device, Load, Trouble, World};
use super::{
    AQUAERO, AQUASTREAM_XT, CONTROL, Called, D5_NEXT, FALLBACK, FARBWERK_360, FULL, HIGH_FLOW,
    HOLD, LEAKSHIELD, MAXIMUM, MINIMUM, MODE, OCTO, POINTS, POWERS, PRESET, PUMP_FLOOR, QUADRO,
    REST, SOURCE, VISION, board, put, word,
};
use crate::record::{Answer, Time as _, Write};

mod answers;
mod copies;
mod later;
mod start;
mod stops;
mod words;

type Files = BTreeMap<String, Vec<u8>>;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("coldplate-trial-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn keep(&self) -> Keep {
        Keep::at(self.0.join("state")).unwrap()
    }

    fn login(&self) -> Login {
        Login {
            config: self.0.join("config"),
            systemd: true,
            program: Program {
                path: "/home/a b/100%/Coldplate-Collect.AppImage".into(),
                arguments: vec!["--cli".into()],
            },
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn files(folder: &Path) -> Files {
    fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| {
            let name = e.file_name().into_string().unwrap();
            (name, fs::read(e.path()).unwrap())
        })
        .collect()
}

#[derive(Default)]
struct Table {
    heat: Mutex<Heat>,
    stop: Mutex<bool>,
    shown: Mutex<Vec<Progress>>,
}

impl Desk for Table {
    fn show(&self, progress: &Progress) {
        self.shown.lock().unwrap().push(progress.clone());
    }
    fn stopped(&self) -> bool {
        *self.stop.lock().unwrap()
    }
    fn heat(&self) -> Heat {
        *self.heat.lock().unwrap()
    }
}

const OCTO_CALLED: [Called; 8] = [
    Called::Fan,
    Called::Fan,
    Called::Fan,
    Called::Fan,
    Called::Fan,
    Called::Fan,
    Called::Pump,
    Called::Empty,
];

fn called(product: u16) -> Vec<Called> {
    match product {
        OCTO => OCTO_CALLED.into(),
        QUADRO | AQUAERO => vec![Called::Fan, Called::Fan, Called::Pump, Called::Empty],
        D5_NEXT | AQUASTREAM_XT => vec![Called::Fan],
        _ => Vec::new(),
    }
}

fn unit(world: &World, index: usize) -> Unit {
    let device = world.device(index);
    Unit {
        key: format!("{index}"),
        serial: device.serial(),
        product: device.product,
        name: format!("Device {index}"),
        link: world.link(index),
        claimed: true,
        agreed: true,
        called: called(device.product),
        aquabus: false,
        alarms_off: true,
        least: (0, 0),
        save_by_feature: device.product == D5_NEXT,
    }
}

fn units(world: &World) -> Vec<Unit> {
    let count = world.open().devices.len();
    (0..count).map(|n| unit(world, n)).collect()
}

fn go(world: &World, folder: &Folder, desk: &Table) -> Report {
    run(
        units(world),
        &Task::default(),
        &folder.keep(),
        &folder.login(),
        desk,
        world,
    )
}

fn facts(device: &Device, called: Vec<Called>) -> Facts {
    let world = World::new(vec![device.clone()]);
    world.wait(Duration::from_secs(2));
    let status = world.link(0).input(Duration::ZERO).unwrap().unwrap();
    Facts {
        called,
        alarms_off: true,
        ..Facts::new(device.product, &device.settings, &device.names, &status)
    }
}

fn assert_back(now: &Device, was: &Device, at: &str) {
    assert!(now.settings == was.settings, "settings differ {at}");
    assert!(now.names == was.names, "names differ {at}");
    assert!(now.saved == was.saved, "saved bytes differ {at}");
}

struct Moment {
    device: Device,
    write: Write,
    files: Files,
}

fn moments(device: &Device) -> (Vec<Moment>, Report) {
    let folder = Folder::new();
    let world = World::new(vec![device.clone()]);
    let taken: Arc<Mutex<Vec<Moment>>> = Arc::default();
    let (kept, state) = (taken.clone(), folder.0.join("state"));
    world.open().hook = Some(Box::new(move |_, device, write| {
        let known = matches!(write, Write::Bulk(r) if r[0] == 4);
        let mut all = kept.lock().unwrap();
        if !known || all.len() < 3 {
            all.push(Moment {
                device: device.clone(),
                write: write.clone(),
                files: files(&state),
            });
        }
        None
    }));
    let report = go(&world, &folder, &Table::default());
    world.open().hook = None;
    assert_eq!(report.stopped, None);
    for unit in &report.units {
        assert!(unit.whole);
        assert_eq!(unit.ended, None);
        assert_eq!(unit.restored, Ok(()));
    }
    assert_back(&world.device(0), device, "after a whole run");
    assert!(folder.keep().pending().is_empty());
    let moments = std::mem::take(&mut *taken.lock().unwrap());
    (moments, report)
}

fn planned(moment: &Moment) -> Option<Kept> {
    let folder = Folder::new();
    let keep = folder.keep();
    for (name, bytes) in &moment.files {
        fs::write(keep.folder().join(name), bytes).unwrap();
    }
    keep.pending().pop()
}

#[test]
fn every_change_is_on_disk_first_and_a_crash_at_any_write_restores_byte_for_byte() {
    for (product, firmware) in [
        (OCTO, 1021),
        (QUADRO, 1033),
        (D5_NEXT, 1019),
        (HIGH_FLOW, 1017),
        (AQUAERO, 2104),
        (AQUASTREAM_XT, 1),
        (FARBWERK_360, 1022),
        (VISION, 1018),
    ] {
        let mut device = Device::new(product, firmware);
        if product == OCTO {
            let out = board(OCTO).unwrap().outs[1];
            device.change(|s| put(s, out.control + SOURCE, 7));
        }
        let (moments, report) = moments(&device);
        assert!(!report.units[0].steps.is_empty());
        for (n, moment) in moments.iter().enumerate() {
            let at = format!("{product:04x} write {n}");
            let kept = planned(moment).expect("the baseline is on disk before the first write");
            assert_eq!(kept.baseline.settings, device.settings, "{at}");
            assert_eq!(kept.baseline.names, device.names, "{at}");
            let last = |what| kept.planned.iter().rev().find(|p| p.what == what);
            match &moment.write {
                Write::Feature(r) if *r != kept.baseline.settings && r.len() > 11 => {
                    let what = if r[0] == 8 {
                        What::Names
                    } else {
                        What::Settings
                    };
                    let known = r[..] == kept.baseline.names[..];
                    let on_disk = last(what).is_some_and(|p| p.report == *r);
                    assert!(known || on_disk || *r == kept.baseline.safe, "{at}");
                }
                Write::Bulk(r) if r[0] == 0x0C => {
                    assert!(
                        last(What::Overrides).is_some_and(|p| p.report == *r),
                        "{at}"
                    );
                }
                _ => {}
            }
            for (applied, cut, held) in [
                (false, false, true),
                (true, false, true),
                (false, false, false),
                (true, false, false),
                (false, true, false),
                (true, true, false),
            ] {
                let mut left = moment.device.clone();
                if applied {
                    left.accept(&moment.write);
                }
                if cut {
                    left.power_cut();
                }
                let world = World::new(vec![left]);
                world.wait(Duration::from_secs(20));
                let how = How {
                    held,
                    ..How::default()
                };
                let end = restore(&kept, world.link(0).as_mut(), &world, how)
                    .unwrap_or_else(|e| panic!("{at} {applied} {cut} {held}: {e}"));
                assert!(!matches!(end.0, Restored::Ask(_)), "{at} {:?}", end.0);
                let at = format!("{at}, applied {applied}, power cut {cut}, guard {held}");
                assert_back(&world.device(0), &device, &at);
                assert_eq!(world.device(0).overrides, device.overrides, "{at}");
            }
        }
    }
}

fn least(f: &Facts, report: &[u8], n: usize) -> u16 {
    let out = board(f.product).unwrap().outs[n];
    let control = &report[out.control..out.control + CONTROL];
    match control[MODE] {
        0 => word(control, PRESET),
        1 if report[out.setup] & HOLD != 0 => word(report, out.setup + MINIMUM),
        2 => (0..POINTS)
            .map(|i| word(control, POWERS + 2 * i))
            .min()
            .unwrap(),
        _ => 0,
    }
}

fn check_pumps(f: &Facts, truly: &[usize]) {
    let board = board(f.product).unwrap();
    let frozen = f.frozen();
    let mut proven = false;
    let pumps: Vec<usize> = (0..board.outs.len())
        .filter(|n| {
            truly.contains(n)
                || board.outs[*n].pump
                || !matches!(f.called.get(*n), Some(Called::Fan | Called::Empty) | None)
        })
        .collect();
    let safe = f.net.is_none().then(|| f.safe());
    for &n in &pumps {
        assert!(least(f, &frozen, n) >= REST);
        assert!(safe.as_ref().is_none_or(|s| least(f, s, n) == FULL));
    }
    for test in plan(f) {
        proven |= f.net == Some(true) && !matches!(test.name, "drives" | "expiry");
        for one in &test.moves {
            match &one.act {
                Act::Settings(patches) => {
                    let touched = |r: std::ops::Range<usize>| {
                        patches
                            .iter()
                            .any(|(at, b)| *at < r.end && at + b.len() > r.start)
                    };
                    for &n in &pumps {
                        let out = board.outs[n];
                        if !touched(out.setup..out.setup + 9)
                            && !touched(out.control..out.control + CONTROL)
                        {
                            continue;
                        }
                        let mut report = frozen.clone();
                        for (at, b) in patches {
                            report[*at..at + b.len()].copy_from_slice(b);
                        }
                        let low = least(f, &report, n);
                        assert!(low >= PUMP_FLOOR, "{} {:?}", test.name, f.called);
                        assert!(proven || low >= REST, "{} {:?}", test.name, f.called);
                        assert_eq!(word(&report, out.setup + FALLBACK), FULL);
                        assert_eq!(word(&report, out.setup + MAXIMUM), FULL);
                    }
                }
                Act::Overrides(all) => {
                    for &n in &pumps {
                        assert_eq!(all[n], coldplate_proto::octo::Override::NONE);
                    }
                }
                _ => {}
            }
        }
    }
}

fn answers(count: usize) -> impl Iterator<Item = Vec<Called>> + Clone {
    let kinds = |count: usize, k: usize| {
        use Called::{Empty, Fan, Pump, Shared, Unsure};
        let mut kinds = vec![Fan, Pump, Empty, Unsure, Shared];
        if count > 4 {
            kinds.remove(3 + k % 2);
        }
        kinds
    };
    let some = kinds(count, 0).len();
    (0..some.pow(count as u32)).map(move |n| {
        (0..count)
            .map(|k| kinds(count, k)[n / some.pow(k as u32) % some])
            .collect()
    })
}

#[test]
fn no_answers_let_a_pump_go_below_its_limit() {
    let turning = Some(Turn {
        power: FULL,
        current: 0,
        rpm: 4_800,
    });
    let fan = Some(Turn {
        power: FULL,
        current: 150,
        rpm: 1_600,
    });
    let silent = Some(Turn {
        power: FULL,
        ..Turn::default()
    });
    for (product, asked, pump) in [(OCTO, 8, 6), (QUADRO, 4, 2), (D5_NEXT, 1, 1)] {
        let device = Device::new(product, 1020);
        let start = facts(&device, Vec::new());
        let count = board(product).unwrap().outs.len();
        let all: Vec<_> = answers(asked).collect();
        std::thread::scope(|scope| {
            for part in all.chunks(all.len().div_ceil(16)) {
                let start = start.clone();
                scope.spawn(move || {
                    for called in part {
                        for (net, silence) in [
                            (None, false),
                            (Some(true), false),
                            (Some(true), true),
                            (Some(false), true),
                        ] {
                            let mut f = start.clone();
                            f.called.clone_from(called);
                            f.net = net;
                            if net.is_some() {
                                f.found = (0..count)
                                    .map(|n| match n {
                                        _ if n == pump => turning,
                                        _ if silence => silent,
                                        _ => fan,
                                    })
                                    .collect();
                            }
                            let truly: &[usize] = if net.is_some() { &[pump] } else { &[] };
                            check_pumps(&f, truly);
                        }
                    }
                });
            }
        });
    }
}

#[test]
fn a_run_freezes_first_and_proves_the_net_before_any_low_step() {
    for product in [OCTO, QUADRO, D5_NEXT] {
        let device = Device::new(product, 1020);
        let (_, report) = moments(&device);
        let unit = &report.units[0];
        assert_eq!(unit.facts.net, Some(true));
        let frozen = unit.facts.frozen();
        let first = unit
            .steps
            .iter()
            .find_map(|s| match &s.write {
                Write::Feature(r) => Some(r),
                _ => None,
            })
            .unwrap();
        assert_eq!(*first, frozen);
        let prover = if product == D5_NEXT {
            "control"
        } else {
            "expiry"
        };
        let proof = unit.steps.iter().position(|s| s.test == prover).unwrap();
        for (k, step) in unit.steps.iter().enumerate() {
            let Write::Feature(r) = &step.write else {
                continue;
            };
            if r.len() != frozen.len() || *r == device.settings {
                continue;
            }
            for n in 0..board(product).unwrap().outs.len() {
                let low = least(&unit.facts, r, n);
                let regulated = r[board(product).unwrap().outs[n].control] == 1;
                assert!(
                    k > proof || low >= REST || regulated,
                    "{} step {k}",
                    step.test
                );
            }
        }
    }
}

#[test]
fn without_a_proven_net_nothing_goes_below_60_percent() {
    for product in [OCTO, QUADRO] {
        let mut device = Device::new(product, 1020);
        device.expires = Duration::from_secs(9_999);
        let outs = board(product).unwrap().outs;
        device.change(|s| {
            for out in outs {
                s[out.control + MODE] = 0;
                put(s, out.control + PRESET, 7_000);
            }
        });
        let (_, report) = moments(&device);
        assert_eq!(report.units[0].facts.net, Some(false));
        assert!(report.units[0].steps.iter().any(|s| s.test == "steps"));
        let folder = Folder::new();
        let world = World::new(vec![device.clone()]);
        world.open().devices[0].least.fill(u16::MAX);
        go(&world, &folder, &Table::default());
        assert!(world.device(0).least.iter().all(|&p| p >= REST));
    }
}

#[test]
fn an_output_that_turns_out_to_be_a_pump_is_treated_as_one() {
    let device = Device::new(OCTO, 1020);
    let world = World::new(vec![device.clone()]);
    let folder = Folder::new();
    let mut one = unit(&world, 0);
    one.called = vec![Called::Fan; 8];
    one.called[7] = Called::Unsure;
    let report = run(
        vec![one],
        &Task::default(),
        &folder.keep(),
        &folder.login(),
        &Table::default(),
        &world,
    );
    let lanes = report.units[0].facts.lanes();
    assert_eq!(report.stopped, None);
    assert_eq!(lanes[6].role, Role::Pump);
    assert_eq!(
        (lanes[7].role, lanes[7].why),
        (Role::Still, Some(Why::NoSpeed))
    );
    let least = world.device(0).least;
    assert_eq!(least[0], 0);
    assert!(least[6] >= PUMP_FLOOR && least[7] >= 4_000);
    assert_back(&world.device(0), &device, "after the run");
}

#[test]
fn steps_that_could_trip_an_alarm_are_left_out() {
    let mut device = Device::new(OCTO, 1020);
    device.change(|s| put(s, 0x650, 1 << 2));
    let mut f = facts(&device, called(OCTO));
    f.net = Some(true);
    let lanes = f.lanes();
    assert_eq!(
        (lanes[2].floor, lanes[2].why),
        (lanes[2].rest, Some(Why::SpeedAlarm))
    );
    assert_eq!(lanes[1].floor, 0);
    let out = board(OCTO).unwrap().outs[2];
    for test in plan(&f) {
        for one in &test.moves {
            if let Act::Settings(patches) = &one.act {
                let report = f.patched(&f.frozen(), patches);
                if report[out.control] != 0 || word(&report, out.control + PRESET) <= FULL {
                    assert!(least(&f, &report, 2) >= lanes[2].rest, "{}", test.name);
                }
            }
        }
    }
    f.flow_alarm = true;
    let lanes = f.lanes();
    assert_eq!(
        (lanes[6].floor, lanes[6].why),
        (lanes[6].rest, Some(Why::FlowAlarm))
    );
    assert!(pump_stop(&f, 6).is_none());
    let (moments, _) = moments(&device);
    let low = moments.iter().any(|m| m.device.least[2] < 4_000);
    assert!(!low);

    let mut meter = Device::new(HIGH_FLOW, 1017);
    meter.change(|s| s[0x29B] = 0x0F);
    let names: Vec<_> = plan(&facts(&meter, Vec::new()))
        .iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(names, ["store", "name"]);
}

#[test]
fn an_aquaero_that_controls_the_outputs_keeps_them() {
    for product in [OCTO, QUADRO] {
        let device = Device::new(product, 1034);
        let mut f = facts(&device, called(product));
        f.aquabus = true;
        for test in plan(&f) {
            assert!(matches!(test.name, "range" | "name"), "{}", test.name);
        }
        assert_eq!(f.frozen(), device.settings);
    }
}

fn stopped(
    change: impl Fn(&mut Device) + Send + Sync + 'static,
    desk: &Table,
) -> (Stop, World, Device) {
    let mut device = Device::new(OCTO, 1020);
    device.flow = 1_200;
    let mut shield = Device::new(LEAKSHIELD, 1_000);
    shield.serial = (7, 7);
    let world = World::new(vec![device.clone(), shield]);
    let folder = Folder::new();
    let worker = world.clone();
    let change = Arc::new(change);
    struct Late<'a> {
        world: World,
        change: Arc<dyn Fn(&mut Device) + Send + Sync>,
        desk: &'a Table,
        done: Mutex<bool>,
    }
    impl Desk for Late<'_> {
        fn show(&self, progress: &Progress) {
            if progress.test == "holds" && !*self.done.lock().unwrap() {
                *self.done.lock().unwrap() = true;
                let mut inner = self.world.open();
                inner.devices.iter_mut().for_each(|d| (self.change)(d));
            }
        }
        fn stopped(&self) -> bool {
            *self.done.lock().unwrap() && self.desk.stopped()
        }
        fn heat(&self) -> Heat {
            if *self.done.lock().unwrap() {
                self.desk.heat()
            } else {
                Heat::default()
            }
        }
    }
    let late = Late {
        world: worker,
        change,
        desk,
        done: Mutex::new(false),
    };
    let report = run(
        units(&world),
        &Task::default(),
        &folder.keep(),
        &folder.login(),
        &late,
        &world,
    );
    assert!(report.units.iter().all(|unit| !unit.whole));
    (report.stopped.expect("a stop"), world, device)
}

#[test]
fn every_stop_rule_ends_the_run_and_puts_the_settings_back() {
    let calm = Table::default();
    let octo = |change: fn(&mut Device)| {
        move |d: &mut Device| {
            if d.product == OCTO {
                change(d);
            }
        }
    };
    let hot = Table::default();
    hot.heat.lock().unwrap().graphics = Some(85);
    let person = Table::default();
    *person.stop.lock().unwrap() = true;
    type Change = Box<dyn Fn(&mut Device) + Send + Sync>;
    let cases: Vec<(Stop, Change, &Table)> = vec![
        (Stop::WaterWarmer, Box::new(octo(|d| d.warm += 500)), &calm),
        (Stop::WaterHot, Box::new(octo(|d| d.warm = 4_500)), &calm),
        (Stop::ComputerHot, Box::new(|_| ()), &hot),
        (Stop::Person, Box::new(|_| ()), &person),
        (
            Stop::PumpStopped,
            Box::new(octo(|d| d.loads[6] = Load::Nothing)),
            &calm,
        ),
        (Stop::FlowLow, Box::new(octo(|d| d.flow /= 3)), &calm),
        (Stop::Alarm, Box::new(octo(|d| d.alarm = 4)), &calm),
        (Stop::Restarted, Box::new(octo(|d| d.starts += 1)), &calm),
        (
            Stop::Pressure,
            Box::new(|d| {
                if d.product == LEAKSHIELD {
                    d.pressure = -1_500;
                }
            }),
            &calm,
        ),
        (
            Stop::Silent,
            Box::new(|d| {
                if d.product == LEAKSHIELD {
                    d.trouble = Some(Trouble::Hang);
                }
            }),
            &calm,
        ),
    ];
    for (expected, change, desk) in cases {
        let (stop, world, device) = stopped(change, desk);
        assert_eq!(stop, expected);
        if expected != Stop::PumpStopped {
            assert_back(&world.device(0), &device, &format!("{expected:?}"));
        }
    }
}

#[test]
fn a_stop_sends_the_pumps_to_full_power_before_anything_else() {
    let device = Device::new(OCTO, 1020);
    let world = World::new(vec![device.clone()]);
    let folder = Folder::new();
    let desk = Arc::new(Table::default());
    let writes: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let (log, hand) = (writes.clone(), desk.clone());
    let f = facts(&device, called(OCTO));
    world.open().hook = Some(Box::new(move |_, device, write| {
        let stopped = *hand.stop.lock().unwrap();
        if let Write::Feature(r) = write
            && stopped
        {
            log.lock().unwrap().push(r.clone());
        }
        if matches!(write, Write::Bulk(_)) && device.least[6] == PUMP_FLOOR {
            *hand.stop.lock().unwrap() = true;
        }
        None
    }));
    let report = go(&world, &folder, &desk);
    assert_eq!(report.stopped, Some(Stop::Person));
    let writes = writes.lock().unwrap();
    assert_eq!(writes[0], f.safe());
    assert_eq!(least(&f, &writes[0], 6), FULL);
    assert_eq!(writes[1], device.settings);
    assert_back(&world.device(0), &device, "after the stop");
}

#[test]
fn a_device_that_vanishes_keeps_its_baseline_until_it_is_back() {
    for trouble in [
        Trouble::Gone,
        Trouble::Hang,
        Trouble::Refuse,
        Trouble::PowerCut,
    ] {
        let device = Device::new(OCTO, 1020);
        let world = World::new(vec![device.clone()]);
        let folder = Folder::new();
        let mut count = 0;
        world.open().hook = Some(Box::new(move |_, _, write| {
            count += usize::from(matches!(write, Write::Feature(_)));
            (count == 20).then_some(trouble)
        }));
        let report = go(&world, &folder, &Table::default());
        let keep = folder.keep();
        if trouble != Trouble::PowerCut {
            assert!(report.units[0].restored.is_err(), "{trouble:?}");
            let kept = keep.find(OCTO, &device.serial()).unwrap();
            assert!(keep.begin(&kept.baseline).is_err());
            let again = run(
                units(&world),
                &Task::default(),
                &keep,
                &folder.login(),
                &Table::default(),
                &world,
            );
            assert!(again.units[0].steps.is_empty());
            world.open().hook = None;
            world.open().devices[0].trouble = None;
            world.wait(Duration::from_secs(5));
            let how = How::default();
            restore(&kept, world.link(0).as_mut(), &world, how).unwrap();
            keep.settle(OCTO, &device.serial()).unwrap();
        }
        assert!(keep.pending().is_empty());
        assert_back(&world.device(0), &device, &format!("{trouble:?}"));
    }
}

#[test]
fn a_restore_asks_about_changes_that_are_not_from_a_test() {
    let device = Device::new(OCTO, 1020);
    let (moments, _) = moments(&device);
    let moment = moments
        .iter()
        .rev()
        .find(|m| m.device.settings[0x5A + 85 * 6] == 2 && m.device.settings != device.settings)
        .unwrap();
    let kept = planned(moment).unwrap();
    let out = board(OCTO).unwrap().outs[3];
    for (choice, power) in [(Choice::PutBack, 4_000), (Choice::KeepNew, 5_550)] {
        let mut changed = moment.device.clone();
        changed.change(|s| {
            s[out.control + MODE] = 0;
            put(s, out.control + PRESET, 5_550);
        });
        let world = World::new(vec![changed]);
        world.wait(Duration::from_secs(2));
        let mut link = world.link(0);
        let how = How::default();
        let (end, _) = restore(&kept, link.as_mut(), &world, how).unwrap();
        let Restored::Ask(places) = end else {
            panic!("{end:?}");
        };
        assert_eq!(places.len(), 1);
        let now = world.device(0).settings;
        assert_eq!(word(&now, out.control + PRESET), 5_550);
        let pump = board(OCTO).unwrap().outs[6];
        let whole = pump.control..pump.control + CONTROL;
        assert_eq!(now[whole.clone()], device.settings[whole]);
        let how = How {
            choice: Some(choice),
            ..How::default()
        };
        let (end, _) = restore(&kept, link.as_mut(), &world, how).unwrap();
        assert!(!matches!(end, Restored::Ask(_)));
        assert_eq!(word(&world.device(0).settings, out.control + PRESET), power);
    }
}

#[test]
fn another_device_or_firmware_gets_no_old_settings() {
    let device = Device::new(OCTO, 1020);
    let (moments, _) = moments(&device);
    let kept = planned(moments.last().unwrap()).unwrap();
    let mut other = device.clone();
    other.serial.1 += 1;
    let mut newer = device;
    newer.firmware = 1021;
    for one in [other, newer] {
        let world = World::new(vec![one.clone()]);
        world.wait(Duration::from_secs(2));
        assert!(restore(&kept, world.link(0).as_mut(), &world, How::default()).is_err());
        assert_eq!(world.device(0).settings, one.settings);
    }
}

#[test]
fn nothing_is_written_without_a_claim_or_a_yes() {
    for (claimed, agreed) in [(false, true), (true, false)] {
        let world = World::new(vec![Device::new(OCTO, 1020)]);
        world.open().hook = Some(Box::new(|_, _, write| panic!("{write:?}")));
        let folder = Folder::new();
        let mut one = unit(&world, 0);
        (one.claimed, one.agreed) = (claimed, agreed);
        let task = Task::default();
        let report = run(
            vec![one],
            &task,
            &folder.keep(),
            &folder.login(),
            &Table::default(),
            &world,
        );
        assert!(report.units[0].steps.is_empty());
    }
}

#[test]
fn the_safety_check_refuses_what_a_plan_never_asks_for() {
    let device = Device::new(OCTO, 1020);
    let mut f = facts(&device, called(OCTO));
    f.net = Some(true);
    let whole = 0..f.settings.len();
    let check = |f: &Facts, write: Write| {
        let order = Order {
            facts: f,
            test: "steps",
            spans: std::slice::from_ref(&whole),
            agreed: true,
            claimed: true,
            zero: None,
            settings: &f.settings,
            names: &f.names,
            feeding: true,
            fresh: true,
            halted: false,
            truth: None,
        };
        judge(&order, &write).is_ok()
    };
    let frozen = f.frozen();
    let with = |at: usize, value: u16| {
        let bytes = value.to_be_bytes().to_vec();
        Write::Feature(f.patched(&frozen, &[(at, bytes)]))
    };
    let pump = board(OCTO).unwrap().outs[6];
    assert!(check(&f, Write::Feature(frozen.clone())));
    assert!(!check(&f, with(pump.control + PRESET, 5_999)));
    assert!(!check(&f, with(0x02, 0x0103)));
    assert!(!check(&f, with(0x64F, 0x0200)));
    assert!(!check(&f, with(0x650, 1)));
    let mut torn = frozen.clone();
    torn[pump.control + PRESET + 1] ^= 1;
    assert!(!check(&f, Write::Feature(torn)));
    for command in [
        vec![2, 0, 0, 0, 0x64, 0, 0, 0, 0, 0x3C, 0xCE],
        vec![6, 0, 2, 0, 0, 0, 0],
        vec![0x0A; 51],
    ] {
        assert!(!check(&f, Write::Output(command.clone())));
        assert!(!check(&f, Write::Feature(command.clone())));
        assert!(!check(&f, Write::Bulk(command)));
    }
}

#[test]
fn the_pump_test_needs_its_own_yes_and_warns_if_the_pump_stays_off() {
    for product in [OCTO, D5_NEXT] {
        for load in [Load::Pump, Load::Stuck] {
            let n = if product == OCTO { 6 } else { 1 };
            let mut device = Device::new(product, 1020);
            device.loads[n] = load;
            let world = World::new(vec![device.clone()]);
            let folder = Folder::new();
            {
                let mut inner = world.open();
                inner.devices[0].loads[n] = Load::Pump;
            }
            world.wait(Duration::from_secs(2));
            world.open().devices[0].loads[n] = load;
            let found = Turn {
                power: FULL,
                current: 0,
                rpm: 4_800,
            };
            let task = Task {
                zero: vec![PumpTest {
                    unit: 0,
                    output: n,
                    found,
                }],
                quick: None,
            };
            let desk = Table::default();
            let report = run(
                units(&world),
                &task,
                &folder.keep(),
                &folder.login(),
                &desk,
                &world,
            );
            let after = world.device(0);
            assert_eq!(after.least[n], 0, "{product:04x}");
            assert_eq!(
                report.danger.is_some(),
                load == Load::Stuck,
                "{product:04x}"
            );
            assert_eq!(
                desk.shown
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|p| p.warning.is_some()),
                load == Load::Stuck
            );
            if load == Load::Pump {
                assert_back(&after, &device, "after the pump test");
            }
        }
    }
}

#[test]
fn a_leakshield_gets_only_the_true_pump_speed_and_flow() {
    let mut pump = Device::new(D5_NEXT, 1019);
    pump.flow = 1_200;
    let mut shield = Device::new(LEAKSHIELD, 1_000);
    shield.serial = (7, 7);
    let world = World::new(vec![pump, shield]);
    let folder = Folder::new();
    let report = go(&world, &folder, &Table::default());
    let steps = &report.units[1].steps;
    assert_eq!(report.stopped, None);
    assert_eq!(steps.len(), 2);
    for step in steps {
        let Write::Bulk(packet) = &step.write else {
            panic!("{:?}", step.write);
        };
        assert_eq!(packet.len(), 51);
        assert_eq!(step.answer, Answer::Ok);
        assert!((3_200..=4_800).contains(&word(packet, 1)));
    }
}

#[test]
fn the_login_start_runs_the_same_program_and_removes_itself() {
    let folder = Folder::new();
    for systemd in [true, false] {
        let login = Login {
            systemd,
            ..folder.login()
        };
        login.add(&folder.keep()).unwrap();
        login.add(&folder.keep()).unwrap();
        assert!(login.present());
        let file = if systemd {
            "config/systemd/user/coldplate-collect-restore.service"
        } else {
            "config/autostart/coldplate-collect-restore.desktop"
        };
        let text = fs::read_to_string(folder.0.join(file)).unwrap();
        assert!(text.contains(&format!("\"XDG_STATE_HOME={}\"", folder.0.display())));
        assert!(text.contains("COLDPLATE_COLLECT_RESTORE=1"));
        assert!(text.contains("\"/home/a b/100%%/Coldplate-Collect.AppImage\" \"--cli\""));
        login.remove();
        assert!(!login.present());
    }
}
