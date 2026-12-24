use super::super::plan::minutes;
use super::super::words::{changes, left_out};
use super::*;

const TESTED: [u16; 8] = [
    OCTO,
    QUADRO,
    D5_NEXT,
    HIGH_FLOW,
    AQUAERO,
    AQUASTREAM_XT,
    FARBWERK_360,
    VISION,
];

fn untouched(world: &World, units: Vec<Unit>) {
    world.open().hook = Some(Box::new(|_, _, write| panic!("{write:?}")));
    let folder = Folder::new();
    let report = run(
        units,
        &Task::default(),
        &folder.keep(),
        &folder.login(),
        &Table::default(),
        world,
    );
    assert!(report.units.iter().all(|u| u.ended.is_some()));
    assert!(folder.keep().pending().is_empty());
}

#[test]
fn a_device_with_an_unknown_settings_structure_is_only_read() {
    for product in [OCTO, QUADRO, D5_NEXT, HIGH_FLOW, FARBWERK_360] {
        let mut device = Device::new(product, 1020);
        device.change(|s| s[2] = 9);
        let left = left_out(&facts(&device, called(product)));
        assert!(left[0].starts_with("This device is only read"), "{left:?}");
        let world = World::new(vec![device]);
        untouched(&world, units(&world));
    }
}

#[test]
fn unreadable_settings_give_no_tests_and_a_reason() {
    for product in TESTED {
        let f = Facts::new(product, &[], &[], &[]);
        assert!(plan(&f).is_empty() && changes(&f).is_empty());
        assert_eq!((minutes(&f), left_out(&f).len()), (0, 1));
    }
}

#[test]
fn a_device_without_a_serial_number_of_its_own_is_not_tested() {
    for product in [OCTO, D5_NEXT, HIGH_FLOW] {
        let world = World::new(vec![Device::new(product, 1020)]);
        for serial in ["", "00001-00002"] {
            let mut one = unit(&world, 0);
            one.serial = serial.into();
            untouched(&world, vec![one]);
        }
        let twins = World::new(vec![Device::new(product, 1020), Device::new(product, 1020)]);
        untouched(&twins, units(&twins));
    }
}

#[test]
fn a_device_that_refuses_the_first_setting_is_given_back_before_the_others_are_tested() {
    let mut other = Device::new(D5_NEXT, 1019);
    other.serial = (5, 5);
    let device = Device::new(OCTO, 1020);
    let world = World::new(vec![device.clone(), other]);
    let order: Arc<Mutex<Vec<usize>>> = Arc::default();
    let log = order.clone();
    world.open().hook = Some(Box::new(move |index, _, write| {
        log.lock().unwrap().push(index);
        let settings = matches!(write, Write::Feature(r) if r.len() > 11);
        (index == 0 && settings).then_some(Trouble::Refuse)
    }));
    let folder = Folder::new();
    let report = go(&world, &folder, &Table::default());
    assert!(report.units[0].ended.is_some());
    assert_eq!([0, 1].map(|n| report.units[n].whole), [false, true]);
    assert_eq!(
        (report.stopped, report.units[1].ended.as_ref()),
        (None, None)
    );
    assert!(order.lock().unwrap().is_sorted());
    assert_back(&world.device(0), &device, "after the refusal");
}

#[test]
fn a_quadro_whose_alarms_may_be_on_never_runs_slower_than_before() {
    let mut device = Device::new(QUADRO, 1033);
    device.change(|s| {
        for out in board(QUADRO).unwrap().outs {
            s[out.control + MODE] = 0;
            put(s, out.control + PRESET, 7_000);
        }
    });
    let world = World::new(vec![device.clone()]);
    let folder = Folder::new();
    let mut one = unit(&world, 0);
    one.alarms_off = false;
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
    assert!(unit.steps.iter().any(|s| s.test == "steps"));
    assert!(world.device(0).least.iter().all(|&power| power >= 7_000));
    assert!(unit.facts.stoppable().is_empty());
    assert!(left_out(&unit.facts).iter().any(|t| t.contains("QUADRO")));
    assert_back(&world.device(0), &device, "after the run");
}
