use coldplate_proto::octo::{SAVE_REPORT, override_packet};

use super::super::plan::{Test, least};
use super::super::safety::PUMP_STOP;
use super::*;

const fn turns(current: u16, rpm: u16) -> Turn {
    Turn {
        power: FULL,
        current,
        rpm,
    }
}

const FAN: Turn = turns(150, 1_600);
const NOTHING: Turn = turns(0, 0);
const LOADS: [Turn; 3] = [FAN, turns(0, 1_600), NOTHING];
const ANSWERS: [Called; 3] = [Called::Fan, Called::Empty, Called::Unsure];

fn refused(f: &Facts, tests: &[Test], zero: Option<usize>) -> Option<String> {
    let (mut settings, mut names) = (f.frozen(), f.names.clone());
    let mut feeding = false;
    for test in tests {
        for one in &test.moves {
            let mut spans = Vec::new();
            let write = match &one.act {
                Act::Settings(patches) => {
                    spans = patches.iter().map(|(at, b)| *at..at + b.len()).collect();
                    settings = f.patched(&f.frozen(), patches);
                    Write::Feature(settings.clone())
                }
                Act::Found => {
                    settings.clone_from(&f.settings);
                    Write::Feature(settings.clone())
                }
                Act::Names(patches) => {
                    spans = patches.iter().map(|(at, b)| *at..at + b.len()).collect();
                    names = f.patched(&f.names, patches);
                    Write::Feature(names.clone())
                }
                Act::OldNames => {
                    names.clone_from(&f.names);
                    Write::Feature(names.clone())
                }
                Act::Save => Write::Output(SAVE_REPORT.to_vec()),
                Act::Overrides(all) => Write::Bulk(override_packet(all).to_vec()),
                act => {
                    feeding = matches!(act, Act::Lanes { .. });
                    continue;
                }
            };
            let order = Order {
                facts: f,
                test: test.name,
                spans: &spans,
                agreed: true,
                claimed: true,
                zero,
                settings: &settings,
                names: &names,
                feeding,
                fresh: true,
                halted: false,
                truth: None,
            };
            if let Err(why) = judge(&order, &write) {
                return Some(format!("{}: {why}", test.name));
            }
        }
    }
    None
}

fn owners(product: u16) -> Vec<Facts> {
    let outs = board(product).unwrap().outs;
    let owner = |power: u16, alarms: bool| {
        let mut device = Device::new(product, 1021);
        device.change(|s| {
            for out in outs {
                s[out.control + MODE] = 0;
                put(s, out.control + PRESET, power);
            }
            match product {
                OCTO if alarms => put(s, 0x650, 0xFF),
                D5_NEXT if alarms => put(s, 0x320, 8),
                _ => {}
            }
        });
        Facts {
            alarms_off: !alarms,
            ..facts(&device, Vec::new())
        }
    };
    let (mut flow, mut warm, mut moved) = (
        owner(7_500, false),
        owner(7_500, false),
        owner(4_000, false),
    );
    flow.flow_alarm = true;
    warm.warm_alarm = true;
    if let Some(all) = &mut moved.overrides {
        all[0].output_scale = 500;
    }
    vec![
        owner(4_000, false),
        owner(7_500, true),
        owner(9_500, true),
        flow,
        warm,
        moved,
    ]
}

#[test]
fn no_owner_gets_a_plan_that_the_safety_check_refuses() {
    let check = |mut f: Facts| {
        let count = board(f.product).unwrap().outs.len();
        for (a, b, rest) in (0..18).map(|n| (n % 3, n / 3 % 3, n / 9)) {
            let others = [(FAN, Called::Fan), (NOTHING, Called::Empty)][rest];
            f.called = vec![others.1; count];
            (f.called[0], f.called[1]) = (ANSWERS[a], ANSWERS[b]);
            (f.found, f.net, f.least) = (Vec::new(), None, (0, 0));
            f.least = least(&f);
            assert_eq!(refused(&f, &plan(&f), None), None, "{f:?}");
            for (c, d) in (0..9).map(|n| (n % 3, n / 3)) {
                f.found = vec![Some(others.0); count];
                (f.found[0], f.found[1]) = (Some(LOADS[c]), Some(LOADS[d]));
                for net in [Some(true), Some(false)] {
                    f.net = net;
                    assert_eq!(refused(&f, &plan(&f), None), None, "{f:?}");
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for owner in [OCTO, QUADRO, D5_NEXT].into_iter().flat_map(owners) {
            scope.spawn(move || check(owner));
        }
    });
}

#[test]
fn a_cooler_without_a_fan_still_gets_its_pump_tested() {
    use Called::{Empty, Fan, Pump};
    let pumps = [vec![Pump; 2], vec![Empty; 6]].concat();
    let only = [vec![Load::Pump; 2], vec![Load::Nothing; 6]].concat();
    let hubs = vec![Load::Pump, Load::Pump, Load::Pump, Load::Nothing];
    for (product, loads, called) in [
        (D5_NEXT, vec![Load::Nothing, Load::Pump], vec![Empty]),
        (OCTO, only, pumps),
        (QUADRO, hubs, vec![Fan, Fan, Pump, Empty]),
    ] {
        let mut device = Device::new(product, 1021);
        device.loads = loads;
        let world = World::new(vec![device.clone()]);
        let folder = Folder::new();
        let mut one = unit(&world, 0);
        one.called = called;
        let report = run(
            vec![one],
            &Task::default(),
            &folder.keep(),
            &folder.login(),
            &Table::default(),
            &world,
        );
        let unit = &report.units[0];
        assert_eq!((report.stopped, unit.ended.as_ref()), (None, None));
        assert_eq!(unit.facts.net, Some(true));
        for name in ["steps", "holds", "jumps"] {
            assert!(unit.steps.iter().any(|s| s.test == name), "{product:04x}");
        }
        let pump = usize::from(product == D5_NEXT);
        assert!(world.device(0).least[pump] <= PUMP_FLOOR + 100);
        assert_back(&world.device(0), &device, "after the run");
    }
}

#[test]
fn a_pump_that_shares_an_output_with_fans_keeps_its_limit() {
    for product in [OCTO, QUADRO, D5_NEXT] {
        let device = Device::new(product, 1021);
        assert_eq!(device.loads[0], Load::Fan);
        let lowest = |said| {
            let world = World::new(vec![device.clone()]);
            let folder = Folder::new();
            let mut one = unit(&world, 0);
            one.called[0] = said;
            let report = run(
                vec![one],
                &Task::default(),
                &folder.keep(),
                &folder.login(),
                &Table::default(),
                &world,
            );
            let unit = &report.units[0];
            assert_eq!((report.stopped, unit.ended.as_ref()), (None, None));
            assert_back(&world.device(0), &device, "after the run");
            let written = unit.steps.iter().filter_map(|step| match &step.write {
                Write::Feature(r) if r.len() == device.settings.len() => {
                    Some(super::least(&unit.facts, r, 0))
                }
                _ => None,
            });
            written.chain([world.device(0).least[0]]).min().unwrap()
        };
        assert_eq!(lowest(Called::Fan), 0, "{product:04x}");
        assert_eq!(lowest(Called::Shared), PUMP_FLOOR, "{product:04x}");
    }
}

#[test]
fn a_pump_with_fans_on_its_output_is_never_stopped() {
    for product in [OCTO, QUADRO, D5_NEXT] {
        let device = Device::new(product, 1020);
        let world = World::new(vec![device.clone()]);
        let folder = Folder::new();
        let mut one = unit(&world, 0);
        one.called[0] = Called::Shared;
        let zero = vec![PumpTest {
            unit: 0,
            output: 0,
            found: FAN,
        }];
        let report = run(
            vec![one],
            &Task { zero, quick: None },
            &folder.keep(),
            &folder.login(),
            &Table::default(),
            &world,
        );
        let unit = &report.units[0];
        assert_eq!((report.stopped, unit.ended.as_ref()), (None, None));
        assert!(unit.steps.iter().all(|s| s.test != PUMP_STOP));
        assert!(world.device(0).least[0] >= PUMP_FLOOR, "{product:04x}");
        assert_back(&world.device(0), &device, "after the run");
    }
}

#[test]
fn the_safety_check_lets_only_a_pump_alone_on_its_output_stop() {
    for product in [OCTO, QUADRO, D5_NEXT] {
        let mut f = facts(&Device::new(product, 1020), called(product));
        f.net = Some(true);
        f.found = f.start.outs.iter().copied().map(Some).collect();
        f.called[0] = Called::Pump;
        let stop = [pump_stop(&f, 0).unwrap()];
        assert_eq!(refused(&f, &stop, Some(0)), None);
        f.called[0] = Called::Shared;
        assert_eq!(pump_stop(&f, 0), None);
        let why = refused(&f, &stop, Some(0)).unwrap();
        assert_eq!(why, "pump-stop: a curve below the limit", "{product:04x}");
    }
}

#[test]
fn the_speed_of_an_output_with_fans_never_reaches_a_leakshield() {
    use Called::{Empty, Fan, Pump, Shared};
    let octo = |last| [vec![Shared], vec![Fan; 5], vec![last, Empty]].concat();
    for (product, called, pump) in [
        (OCTO, octo(Shared), false),
        (OCTO, octo(Pump), true),
        (QUADRO, vec![Shared, Fan, Shared, Empty], false),
        (QUADRO, vec![Shared, Fan, Pump, Empty], true),
        (D5_NEXT, vec![Shared], true),
    ] {
        let mut device = Device::new(product, 1020);
        device.flow = 1_200;
        let mut shield = Device::new(LEAKSHIELD, 1_000);
        shield.serial = (7, 7);
        let world = World::new(vec![device, shield]);
        let folder = Folder::new();
        let mut units = units(&world);
        units[0].called.clone_from(&called);
        let report = run(
            units,
            &Task::default(),
            &folder.keep(),
            &folder.login(),
            &Table::default(),
            &world,
        );
        assert_eq!(report.stopped, None);
        let steps = &report.units[1].steps;
        assert_eq!(!steps.is_empty(), pump, "{called:?}");
        for step in steps {
            let Write::Bulk(packet) = &step.write else {
                panic!("{:?}", step.write);
            };
            assert!(word(packet, 1) >= 3_000, "{called:?} {}", word(packet, 1));
        }
    }
}
