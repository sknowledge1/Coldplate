use super::super::safety::Flow;
use super::*;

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
