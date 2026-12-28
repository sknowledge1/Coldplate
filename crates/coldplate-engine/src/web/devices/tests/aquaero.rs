use coldplate_ipc::AquaeroStatus;
use coldplate_ipc::aquaero::{Names, Snapshot};
use coldplate_proto::aquaero::{self, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STRUCTURE_VERSION};

use super::super::aquaero::Held;
use super::*;

const PRESET_1: u16 = aquaero::CONTROLLER_PRESET;
const PRESET_START: usize = 0x55C;

fn held(controllers: &[(usize, u16)]) -> Held {
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
    for index in 0..12 {
        let block = 0x20C + 20 * index;
        report[block + 6..block + 8].copy_from_slice(&10_000_u16.to_be_bytes());
        report[block + 0x10..block + 0x12].fill(0xff);
    }
    report[PRESET_START..PRESET_START + 2].copy_from_slice(&5000_u16.to_be_bytes());
    for &(number, controller) in controllers {
        let block = 0x20C + 20 * (number - 1);
        report[block + 0x0F] = if number > 4 { 2 } else { 0 };
        report[block + 0x10..block + 0x12].copy_from_slice(&controller.to_be_bytes());
    }
    let settings = aquaero::Settings::from_report(&report).unwrap();
    let status = AquaeroStatus {
        structure: STRUCTURE_VERSION,
        firmware: 2104,
        hardware: 6000,
    };
    let mut snapshot = Snapshot::read(status, &settings).unwrap();
    snapshot.writable = true;
    snapshot.temperatures = Some([Some(3100); 8]);
    Held(Some(Box::new(snapshot)))
}

#[test]
fn a_fan_on_the_aquabus_shows_its_controller_and_where_to_change_it() {
    let held = held(&[
        (1, PRESET_1),
        (5, PRESET_1),
        (6, PRESET_1 + 1),
        (7, PRESET_1),
    ]);
    let has = |slot: &str| slot != "fan7/speed";
    let view = held.view(&has, &Names::default());
    let fans = view["fans"].as_array().unwrap();
    let reads: Vec<&str> = fans
        .iter()
        .map(|fan| fan["read"].as_str().unwrap())
        .collect();
    assert_eq!(
        &reads[..6],
        ["fan1", "fan2", "fan3", "fan4", "fan5", "fan6"]
    );
    assert!(!reads.contains(&"fan7"));
    assert_eq!(fans[4]["mode"], Value::Null);
    assert!(fans[4]["locked"].as_str().unwrap().contains("Fan 1"));
    assert_eq!(fans[5]["locked"], Value::Null);
    assert!(fans[5]["control_name"].as_str().unwrap().contains('2'));
}

#[test]
fn a_shared_preset_asks_about_every_fan_it_reaches() {
    let held = held(&[(1, PRESET_1), (5, PRESET_1), (6, PRESET_1)]);
    let edit = held.edit(&power(4000)).unwrap();
    let keys = held.checks(&edit).unwrap().into_iter();
    let keys: Vec<String> = keys.filter_map(|check| check.once).collect();
    assert_eq!(keys, ["fan1", "fan5", "fan6"]);
}

#[test]
fn a_controller_names_the_targets_an_aquaero_takes() {
    let view = held(&[(1, aquaero::CONTROLLER_PID)]).view(&|_| true, &Names::default());
    assert_eq!(view["fans"][0]["target_range"], json!([100, 8000]));
}

#[test]
fn the_web_page_shows_the_own_names_of_the_right_aquaero() {
    let mut names = Names::default();
    for (key, name) in [("fan1", "GPU Fans"), ("temp1", "Water"), ("pid1", "Quiet")] {
        names.set(key, name).unwrap();
    }
    let view = held(&[(1, aquaero::CONTROLLER_PID)]).view(&|_| true, &names);
    let fan = &view["fans"][0];
    assert_eq!(fan["name"], "GPU Fans (Fan 1)");
    assert_eq!(fan["read"], "fan1");
    assert_eq!(fan["source_name"], "Water (Temperature input 1)");
    let control = fan["control_name"].as_str().unwrap();
    assert!(control.starts_with("Quiet · Controller 1: Water (Temperature input 1)"));

    let mut devices = Devices::default();
    devices.named(&[("55555-00001".to_owned(), names)].into());
    let product = aquaero::USB_PRODUCT_ID;
    devices.seen(&[
        seen("55555-00001", product, "aquaero"),
        seen("55555-00002", product, "aquaero"),
    ]);
    let own = |devices: &Devices| -> Vec<String> {
        let names = devices.units.iter().map(|unit| unit.own_names.fan(1));
        names.collect()
    };
    assert_eq!(own(&devices), ["GPU Fans (Fan 1)", "Fan 1"]);
    devices.named(&BTreeMap::new());
    assert_eq!(own(&devices), ["Fan 1", "Fan 1"]);
}
