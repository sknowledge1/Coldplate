use super::super::plan::{self, minutes};
use super::super::safety::together;
use super::super::words::{changes, left_out};
use super::*;

fn stated(f: &Facts) -> Option<(u16, u16)> {
    let text = changes(f)
        .into_iter()
        .find(|t| t.contains("holds and jumps"))?;
    let mut said = text.split("between ").skip(1).map(|t| {
        let number = t.split(' ').next().unwrap();
        number.parse::<u16>().unwrap() * 100
    });
    let fans = said.next()?;
    Some((fans, said.next().unwrap_or(fans)))
}

fn lowest(f: &Facts) -> Vec<u16> {
    let frozen = f.frozen();
    let mut low = vec![FULL; board(f.product).unwrap().outs.len()];
    for one in plan(f).iter().flat_map(|t| &t.moves) {
        let Act::Settings(patches) = &one.act else {
            continue;
        };
        let mut report = frozen.clone();
        for (at, bytes) in patches {
            report[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        for (n, low) in low.iter_mut().enumerate() {
            *low = least(f, &report, n).min(*low);
        }
    }
    low
}

fn owners(product: u16) -> Vec<Facts> {
    let outs = board(product).unwrap().outs;
    let called = [
        Called::Fan,
        Called::Pump,
        Called::Empty,
        Called::Unsure,
        Called::Shared,
    ];
    let owner = |power: u16, called: Vec<Called>, alarms: u16| {
        let mut device = Device::new(product, 1021);
        device.change(|s| {
            for out in outs {
                s[out.control + MODE] = 0;
                put(s, out.control + PRESET, power);
            }
            match product {
                OCTO => put(s, 0x650, alarms),
                D5_NEXT => put(s, 0x320, alarms << 3),
                _ => {}
            }
        });
        Facts {
            alarms_off: alarms == 0,
            ..facts(&device, called)
        }
    };
    let said: Vec<(Vec<Called>, u16)> = if product == OCTO {
        let kinds: Vec<_> = (0..10).map(|k| (called[k % 5], k / 5)).collect();
        (1..1_024usize)
            .filter(|set| set.count_ones() < 5)
            .map(|set| {
                let some = kinds.iter().enumerate().filter(|(k, _)| set & 1 << k != 0);
                let some: Vec<_> = some.map(|(_, kind)| *kind).collect();
                let all = (0..8).map(|n| some[n % some.len()]);
                let alarms = all.clone().enumerate().map(|(n, (_, on))| (on as u16) << n);
                (
                    all.clone().map(|(called, _)| called).collect(),
                    alarms.sum(),
                )
            })
            .collect()
    } else {
        let asked = outs.iter().filter(|out| !out.pump).count();
        answers(asked)
            .flat_map(|called| [(called.clone(), 0), (called, 1)])
            .collect()
    };
    let mut all = Vec::new();
    for (called, alarms) in said {
        for power in [4_000, 7_500, 9_500] {
            let f = owner(power, called.clone(), alarms);
            let (mut flow, mut warm) = (f.clone(), f.clone());
            flow.flow_alarm = true;
            warm.warm_alarm = true;
            all.extend([f, flow, warm]);
        }
    }
    all
}

#[test]
fn the_text_states_the_lowest_power_of_the_plan() {
    let check = |f: &Facts| {
        let (fans, pumps) = stated(f).unwrap();
        let mut sure = f.clone();
        sure.net = Some(true);
        let lowest = lowest(&sure);
        for (stated, others) in [(fans, Called::Pump), (pumps, Called::Fan)] {
            let group = (0..lowest.len()).filter(|&n| match f.called(n) {
                Called::Empty => others == Called::Pump,
                called => called != others,
            });
            if let Some(planned) = group.map(|n| lowest[n]).min() {
                let said = (f.product, &f.called, word(&f.settings, 0x650));
                assert_eq!(stated, planned.min(REST), "{said:?} {:?}", changes(f));
            }
        }
    };
    std::thread::scope(|scope| {
        for product in [OCTO, QUADRO, D5_NEXT] {
            scope.spawn(move || owners(product).iter().for_each(check));
        }
    });
}

#[test]
fn the_estimate_stays_near_the_plan() {
    for (product, planned) in [
        (OCTO, 41),
        (QUADRO, 38),
        (D5_NEXT, 30),
        (HIGH_FLOW, 9),
        (AQUAERO, 20),
        (LEAKSHIELD, 7),
        (AQUASTREAM_XT, 3),
        (FARBWERK_360, 5),
        (VISION, 1),
    ] {
        let mut f = facts_or_empty(product);
        f.truth = true;
        let minutes = minutes(&f);
        assert!((1..=planned).contains(&minutes), "{product:04x}: {minutes}");
    }
}

#[test]
fn no_run_goes_below_the_power_in_the_text() {
    let turning = |current, rpm| {
        Some(Turn {
            power: FULL,
            current,
            rpm,
        })
    };
    let [fan, pump, nothing] = [(150, 1_600), (0, 4_800), (0, 0)].map(|(c, r)| turning(c, r));
    let check = |f: &Facts| {
        let (fans, pumps) = stated(f).unwrap();
        let mut run = f.clone();
        run.least = plan::least(f);
        (run.net, run.flow_alarm, run.warm_alarm) = (Some(true), false, false);
        let outs = run.start.outs.len();
        let truly = (0..outs).map(|n| match f.called(n) {
            Called::Pump => pump,
            Called::Empty => nothing,
            _ => fan,
        });
        let truly = truly.collect();
        for found in [
            truly,
            vec![fan; outs],
            vec![pump; outs],
            vec![nothing; outs],
        ] {
            run.found = found;
            for power in [4_000, 9_500] {
                run.start.outs.iter_mut().for_each(|out| out.power = power);
                for (n, lowest) in lowest(&run).into_iter().enumerate() {
                    let stated = match f.called(n) {
                        Called::Pump => pumps,
                        Called::Shared | Called::Unsure => pumps.max(fans),
                        _ => fans,
                    };
                    assert!(lowest >= stated, "{n} {lowest} {:?} {run:?}", changes(f));
                }
            }
        }
    };
    let all = [OCTO, QUADRO, D5_NEXT].map(owners).concat();
    std::thread::scope(|scope| {
        for part in all.chunks(all.len().div_ceil(8)) {
            scope.spawn(move || part.iter().for_each(check));
        }
    });
}

#[test]
fn a_device_gets_no_less_power_than_the_person_read() {
    use Called::{Empty, Fan, Pump, Unsure};
    let octo = [vec![Fan; 2], vec![Unsure; 5], vec![Pump]].concat();
    let loads = [vec![Load::Fan; 2], vec![Load::Nothing; 5], vec![Load::Pump]].concat();
    let quadro = vec![Unsure, Fan, Pump, Empty];
    for (product, called, alarms, cooler, text) in [
        (D5_NEXT, vec![Unsure], 0, false, (2_000, 2_000)),
        (D5_NEXT, vec![Fan], 8, false, (6_000, 2_000)),
        (D5_NEXT, vec![Fan], 4, true, (6_000, 6_000)),
        (OCTO, octo.clone(), 3, false, (2_000, 2_000)),
        (OCTO, octo, 1 << 8, true, (6_000, 6_000)),
        (QUADRO, quadro, 0, false, (0, 2_000)),
    ] {
        let mut device = Device::new(product, 1021);
        device.change(|s| {
            for out in board(product).unwrap().outs {
                s[out.control + MODE] = 0;
                put(s, out.control + PRESET, REST);
            }
            match product {
                OCTO => {
                    put(s, 0x650, alarms);
                    put(s, 0x652, 3_500);
                }
                D5_NEXT => {
                    put(s, 0x320, alarms);
                    put(s, 0x324, 3_500);
                }
                _ => {}
            }
        });
        if product == OCTO {
            device.loads.clone_from(&loads);
        }
        let mut offer = facts(&device, called.clone());
        together(&mut [&mut offer]);
        assert_eq!(stated(&offer), Some(text), "{product:04x} {called:?}");
        if cooler {
            device.warm = 2_800;
        }
        let world = World::new(vec![device.clone()]);
        let folder = Folder::new();
        let mut one = unit(&world, 0);
        (one.called, one.least) = (called, plan::least(&offer));
        let report = run(
            vec![one],
            &Task::default(),
            &folder.keep(),
            &folder.login(),
            &Table::default(),
            &world,
        );
        let ended = &report.units[0].ended;
        assert_eq!((report.stopped, ended.as_ref()), (None, None));
        let lowest = *world.device(0).least.iter().min().unwrap();
        assert_eq!(lowest / 100, text.0.min(text.1) / 100, "{product:04x}");
        assert_back(&world.device(0), &device, "after the run");
    }
}

fn facts_or_empty(product: u16) -> Facts {
    if product == AQUASTREAM_XT {
        let device = Device::new(product, 1);
        let world = World::new(vec![device.clone()]);
        let status = world.link(0).feature(4, 66).unwrap();
        return Facts::new(product, &device.settings, &[], &status);
    }
    facts(&Device::new(product, 1020), called(product))
}

#[test]
fn a_person_reads_what_changes_and_what_is_left_out() {
    for product in [
        OCTO,
        QUADRO,
        D5_NEXT,
        HIGH_FLOW,
        AQUAERO,
        LEAKSHIELD,
        AQUASTREAM_XT,
        FARBWERK_360,
        VISION,
    ] {
        let mut f = facts_or_empty(product);
        f.truth = true;
        assert!(!changes(&f).is_empty(), "{product:04x}");
        assert_eq!(left_out(&f), Vec::<String>::new(), "{product:04x}");
    }
    let mut f = facts_or_empty(OCTO);
    assert!(
        changes(&f)
            .iter()
            .any(|t| t.contains("between 0 and 100 %"))
    );
    f.net = Some(false);
    assert!(
        changes(&f)
            .iter()
            .any(|t| t.contains("between 60 and 100 %"))
    );
    assert!(left_out(&f)[0].contains("nothing went below 60 %"));
    f.net = None;
    f.flow_alarm = true;
    put(&mut f.settings, 0x650, 1 << 2);
    super::super::seal(OCTO, &mut f.settings);
    let left = left_out(&f);
    assert!(left[0].starts_with("Output 3 "), "{left:?}");
    assert!(left[1].starts_with("Pumps "), "{left:?}");
    f.aquabus = true;
    assert!(left_out(&f)[0].contains("aquaero"));
    let unknown = Facts {
        product: 0xF0FF,
        ..Facts::default()
    };
    assert!(changes(&unknown).is_empty());
    assert_eq!(left_out(&unknown).len(), 1);
}

#[test]
fn an_answer_that_leaves_tests_out_is_named() {
    let kinds = [
        Called::Fan,
        Called::Pump,
        Called::Empty,
        Called::Unsure,
        Called::Shared,
    ];
    for product in [OCTO, QUADRO, D5_NEXT] {
        let device = Device::new(product, 1021);
        let outs = board(product).unwrap().outs;
        let asked = outs.iter().filter(|out| !out.pump).count();
        let said = |called| {
            let f = facts(&device, called);
            let names: Vec<_> = plan(&Facts {
                net: Some(true),
                ..f.clone()
            })
            .iter()
            .map(|t| t.name)
            .collect();
            (f, names)
        };
        let (_, all) = said(vec![Called::Fan; asked]);
        for set in 1..32 {
            let some: Vec<_> = (0..5).filter(|k| set & 1 << k != 0).collect();
            let called = (0..asked).map(|n| kinds[some[n % some.len()]]);
            let (f, names) = said(called.collect());
            let left = left_out(&f);
            let named = left.iter().any(|t| t.contains("the tests that need a fan"));
            assert_eq!(names != all, named, "{:?} {left:?}", f.called);
            let why = ": the pump test is left out, because the speed shown may be that of a fan.";
            let shared = left.iter().filter(|t| t.ends_with(why)).count();
            let said = f.called.iter().filter(|c| **c == Called::Shared).count();
            assert_eq!(shared, said, "{left:?}");
            assert_eq!(left.len(), said + usize::from(named), "{left:?}");
            if product == D5_NEXT {
                let both = "The fan and the pump follow the water temperature.";
                assert_ne!(changes(&f).iter().any(|t| t == both), named);
            }
        }
    }
}

#[test]
fn an_output_without_a_speed_is_named_without_doubting_the_answer() {
    for product in [OCTO, QUADRO, D5_NEXT] {
        let mut f = facts(&Device::new(product, 1021), called(product));
        f.net = Some(true);
        f.found = f.start.outs.iter().copied().map(Some).collect();
        f.found[0] = Some(Turn::default());
        for (said, lines) in [
            (Called::Empty, 0),
            (Called::Pump, 1),
            (Called::Shared, 1),
            (Called::Unsure, 1),
        ] {
            f.called[0] = said;
            let left = left_out(&f);
            let named = left.iter().filter(|t| t.contains("showed no speed"));
            assert_eq!(named.count(), lines, "{left:?}");
            assert!(
                !left.iter().any(|t| t.contains("may be a pump")),
                "{left:?}"
            );
        }
    }
}
