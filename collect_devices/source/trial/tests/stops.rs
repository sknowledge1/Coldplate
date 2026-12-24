use super::super::safety::Flow;
use super::super::words::left_out;
use super::*;
use crate::record::Step;

struct AtZero {
    world: World,
    output: usize,
    table: Table,
}

impl Desk for AtZero {
    fn show(&self, progress: &Progress) {
        self.table.show(progress);
    }
    fn stopped(&self) -> bool {
        self.world.device(0).least[self.output] == 0
    }
    fn heat(&self) -> Heat {
        Heat::default()
    }
}

#[test]
fn a_pump_that_does_not_start_again_stays_at_full_power_until_the_next_login() {
    for (product, n) in [(OCTO, 6), (D5_NEXT, 1)] {
        for person in [false, true] {
            let device = Device::new(product, 1020);
            let world = World::new(vec![device.clone()]);
            world.wait(Duration::from_secs(2));
            world.open().devices[0].loads[n] = Load::Stuck;
            let folder = Folder::new();
            let (keep, login) = (folder.keep(), folder.login());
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
            let desk = AtZero {
                world: world.clone(),
                output: n,
                table: Table::default(),
            };
            let shown = if person {
                run(units(&world), &task, &keep, &login, &desk, &world)
            } else {
                run(units(&world), &task, &keep, &login, &desk.table, &world)
            };
            let stop = if person {
                Stop::Person
            } else {
                Stop::PumpStopped
            };
            assert_eq!(shown.stopped, Some(stop));
            assert!(shown.danger.is_some() && shown.units[0].restored.is_err());
            let warned = desk.table.shown.lock().unwrap();
            assert!(warned.iter().any(|p| p.warning.is_some()));
            let safe = shown.units[0].facts.safe();
            assert_eq!(least(&shown.units[0].facts, &safe, n), FULL);
            assert_eq!(world.device(0).settings, safe);

            let kept = keep.find(product, &device.serial()).unwrap();
            assert_eq!(kept.baseline.pumps, [n]);
            assert!(login.present());
            let how = How {
                held: true,
                ..How::default()
            };
            let (end, _) = restore(&kept, world.link(0).as_mut(), &world, how).unwrap();
            assert_eq!(end, Restored::Standing);
            assert_eq!(world.device(0).settings, safe);
            restore(&kept, world.link(0).as_mut(), &world, How::default()).unwrap();
            assert_back(&world.device(0), &device, "after the next login");
        }
    }
}

#[test]
fn a_stalled_pump_turns_again_before_its_old_low_power_is_back() {
    let mut device = Device::new(OCTO, 1020);
    let out = board(OCTO).unwrap().outs[6];
    device.change(|s| {
        s[out.control + MODE] = 0;
        put(s, out.control + PRESET, 3_000);
    });
    let world = World::new(vec![device.clone()]);
    world.open().devices[0].loads[6] = Load::Weak;
    let folder = Folder::new();
    let report = go(&world, &folder, &Table::default());
    assert_eq!(report.stopped, Some(Stop::PumpStopped));
    assert_eq!(report.danger, None);
    assert_eq!(report.units[0].restored, Ok(()));
    assert_back(&world.device(0), &device, "after the stall");
    world.wait(Duration::from_secs(5));
    let mut link = world.link(0);
    let mut last = Vec::new();
    while let Some(status) = link.input(Duration::ZERO).unwrap() {
        last = status;
    }
    assert!(word(&last, out.status + 8) > 0);
}

#[test]
fn no_flow_at_a_new_pump_power_ends_the_tests() {
    let mut flow = Flow::default();
    let mut second = 0;
    let mut hear = |power: u16, now: Option<u32>, seconds: u64| {
        let mut stop = None;
        for _ in 0..seconds {
            second += 1;
            stop = stop.or(flow.hear(Duration::from_secs(second), vec![power], now));
        }
        stop
    };
    assert_eq!(hear(100, Some(1_200), 20), None);
    assert_eq!(hear(0, None, 20), None);
    assert_eq!(hear(20, None, 9), None);
    assert_eq!(hear(20, None, 6), Some(Stop::FlowLow));
}

#[test]
fn tests_go_on_above_the_pump_power_that_moves_no_water() {
    for (product, pump) in [(OCTO, 6), (QUADRO, 2), (D5_NEXT, 1)] {
        let mut device = Device::new(product, 1020);
        device.flow = 1_200;
        device.flows_from = 5_000;
        let world = World::new(vec![device.clone()]);
        let folder = Folder::new();
        let report = go(&world, &folder, &Table::default());
        let unit = &report.units[0];
        assert_eq!((report.stopped, unit.ended.as_ref()), (None, None));
        assert!(unit.whole, "{product:04x}");
        for name in ["steps", "holds", "jumps", "boost"] {
            assert!(unit.steps.iter().any(|s| s.test == name), "{name}");
        }
        assert_eq!(world.device(0).least[pump], 4_500, "{product:04x}");
        assert_eq!(unit.facts.flow_floor, Some(5_000), "{product:04x}");
        assert!(left_out(&unit.facts).iter().any(|t| t.contains("50 %")));
        assert_back(&world.device(0), &device, "after the run");

        let at = board(product).unwrap().outs[pump].status;
        let slow = |s: &Step| s.status.iter().any(|(_, r)| word(r, at) < 5_000);
        let dip = unit.steps.iter().position(slow).unwrap();
        let back = &unit.steps[dip + 1];
        assert_eq!(back.test, "steps", "{product:04x}");
        assert_eq!(back.write, Write::Feature(unit.facts.safe()));
        let mut later = unit.steps[dip + 2..].iter();
        assert!(
            !later.any(|s| s.test != "restore" && slow(s)),
            "{product:04x}"
        );
    }
}

#[test]
fn a_flow_meter_of_its_own_raises_only_the_power_of_the_slow_pump() {
    let mut octo = Device::new(OCTO, 1020);
    octo.flows_from = 5_000;
    let mut meter = Device::new(HIGH_FLOW, 1017);
    meter.flow = 1_800;
    let mut all = vec![Device::new(D5_NEXT, 1027), octo, meter];
    for (serial, device) in (1..).zip(&mut all) {
        device.serial = (serial, serial);
    }
    let world = World::new(all.clone());
    let report = go(&world, &Folder::new(), &Table::default());
    assert_eq!(report.stopped, None);
    assert!(report.units.iter().all(|unit| unit.whole));
    let floors = [0, 1].map(|n| report.units[n].facts.flow_floor);
    assert_eq!(floors, [None, Some(5_000)]);
    let least = [(0, 1), (1, 6)].map(|(n, pump)| world.device(n).least[pump]);
    assert_eq!(least, [PUMP_FLOOR, 4_500]);
    for (n, device) in all.iter().enumerate() {
        assert_back(&world.device(n), device, "after the run");
    }
}

#[test]
fn flow_that_does_not_come_back_at_full_power_ends_the_tests() {
    for (product, pump) in [(OCTO, 6), (QUADRO, 2), (D5_NEXT, 1)] {
        let mut device = Device::new(product, 1020);
        device.flow = 1_200;
        device.flows_from = 5_000;
        let world = World::new(vec![device.clone()]);
        let folder = Folder::new();
        struct Dry(World, usize, Table);
        impl Desk for Dry {
            fn show(&self, progress: &Progress) {
                self.2.show(progress);
            }
            fn stopped(&self) -> bool {
                let mut inner = self.0.open();
                let device = &mut inner.devices[0];
                if device.least[self.1] < device.flows_from {
                    device.flow = 0;
                }
                false
            }
            fn heat(&self) -> Heat {
                Heat::default()
            }
        }
        let desk = Dry(world.clone(), pump, Table::default());
        let (keep, login) = (folder.keep(), folder.login());
        let report = run(
            units(&world),
            &Task::default(),
            &keep,
            &login,
            &desk,
            &world,
        );
        assert_eq!(report.stopped, Some(Stop::FlowLow), "{product:04x}");
        assert_eq!(report.units[0].facts.flow_floor, None);
        assert_eq!(world.device(0).least[pump], 4_500, "{product:04x}");
        assert_back(&world.device(0), &device, "after the stop");
    }
}

#[test]
fn only_a_higher_power_of_the_tested_pumps_counts_as_enough() {
    let mut flow = Flow::default();
    let mut second = 0;
    let mut settle = |flow: &mut Flow, level: &[u16], now: u32| {
        for _ in 0..15 {
            second += 1;
            _ = flow.hear(Duration::from_secs(second), level.to_vec(), Some(now));
        }
    };
    for (level, now) in [([100, 80], 1_200), ([70, 80], 900), ([50, 80], 600)] {
        settle(&mut flow, &level, now);
    }
    for now in [300, 0] {
        settle(&mut flow, &[45, 80], now);
        assert_eq!(flow.enough(&(0..1)), Some(5_000));
    }
    assert_eq!(flow.enough(&(1..2)), None);
    settle(&mut flow, &[45, 60], 0);
    assert_eq!(flow.enough(&(0..1)), None);
    assert_eq!(flow.enough(&(0..2)), Some(8_000));
    settle(&mut flow, &[100, 80], 0);
    assert_eq!(flow.enough(&(0..2)), None);
}
