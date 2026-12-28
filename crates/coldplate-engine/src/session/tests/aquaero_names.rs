use coldplate_ipc::aquaero::Names;

use super::*;
use crate::readings::{FanPart, Slot, Source};

const FIRST: &str = "55555-00001";
const OTHER: &str = "55555-00002";

fn with_aquaeros(serials: &[&str]) -> Fixture {
    let mut f = fixture();
    let product = coldplate_proto::aquaero::USB_PRODUCT_ID;
    f.session.seen = serials
        .iter()
        .map(|serial| seen_device(product, serial, "aquaero"))
        .collect();
    let mut hardware = f.session.hardware.clone();
    let slots = [Slot::Temperature(0), Slot::Fan(7, FanPart::Speed)];
    hardware.extend(slots.map(crate::aquaero::info));
    for serial in serials {
        let source = Source::aquaero_usb(serial, "aquaero 6");
        hardware.extend(slots.map(|slot| source.info(slot)));
    }
    f.session.set_hardware(hardware);
    f
}

fn rename(f: &mut Fixture, serial: &str, key: &str, name: &str) -> Outcome {
    let request = Request::SetAquaeroName {
        serial: serial.into(),
        key: key.into(),
        name: name.into(),
    };
    handle(f, request)
}

fn name_of<'a>(f: &'a Fixture, id: &str) -> &'a str {
    let mut sensors = f.session.host_sensors.iter();
    &sensors.find(|sensor| sensor.id == id).unwrap().name
}

fn unit(serial: &str, slot: &str) -> String {
    format!("aquaero-usb/{}/{slot}", crate::readings::serial_id(serial))
}

#[test]
fn a_name_reaches_every_reading_and_changes_no_id_or_history() {
    let mut f = with_aquaeros(&[FIRST]);
    let ids = |f: &Fixture| -> Vec<String> {
        let sensors = f.session.host_sensors.iter();
        sensors.map(|sensor| sensor.id.clone()).collect()
    };
    let before = ids(&f);
    let values = (0..before.len()).map(|index| Some(index as i64)).collect();
    f.session.sample(1, None, values, None).unwrap();
    let history = f.session.history.clone();

    let outcome = rename(&mut f, FIRST, "temp1", " CPU Radiator Temperature ");
    assert_eq!(outcome.reply, [Event::Done]);
    let kinds = [&outcome.broadcast[0], &outcome.broadcast[1]];
    assert!(matches!(
        kinds,
        [Event::AquaeroNames { .. }, Event::HostSensors { .. }]
    ));
    assert_eq!(outcome.broadcast.len(), 2);
    let named = "CPU Radiator Temperature (Temperature input 1)";
    assert_eq!(name_of(&f, "aquaero/temp1"), named);
    assert_eq!(name_of(&f, &unit(FIRST, "temp1")), named);
    assert_eq!(ids(&f), before);
    assert_eq!(f.session.history, history);

    let saved = Config::load(&f.config_path).unwrap();
    let mut names = Names::default();
    names.set("temp1", "CPU Radiator Temperature").unwrap();
    assert_eq!(saved.aquaero_names, [(FIRST.to_owned(), names)].into());
    let again = Session::all_sensors(&f.session.hardware, &saved);
    assert!(
        again
            .iter()
            .any(|s| s.id == "aquaero/temp1" && s.name == named)
    );

    assert_eq!(rename(&mut f, FIRST, "temp1", "").reply, [Event::Done]);
    assert_eq!(name_of(&f, "aquaero/temp1"), "Temperature input 1");
    assert!(
        Config::load(&f.config_path)
            .unwrap()
            .aquaero_names
            .is_empty()
    );
    assert!(f.port.log.is_empty());
}

#[test]
fn a_name_belongs_to_one_aquaero_and_shared_readings_use_the_followed_one() {
    let mut f = with_aquaeros(&[FIRST, OTHER]);
    let shared = "aquaero/fan8/speed";
    let plain = name_of(&f, shared).to_owned();
    for (serial, name) in [(FIRST, "GPU Radiator Fans"), (OTHER, "Case Fans")] {
        assert_eq!(rename(&mut f, serial, "fan8", name).reply, [Event::Done]);
    }
    assert!(name_of(&f, &unit(FIRST, "fan8/speed")).starts_with("GPU Radiator Fans ("));
    assert!(name_of(&f, &unit(OTHER, "fan8/speed")).starts_with("Case Fans ("));
    assert_eq!(name_of(&f, shared), plain);
    f.session.stamp_aquaero(OTHER).unwrap();
    f.session.set_hardware(f.session.hardware.clone());
    assert!(name_of(&f, shared).starts_with("Case Fans ("));
}

#[test]
fn a_refused_name_saves_nothing() {
    let mut f = with_aquaeros(&[FIRST]);
    let long = "a".repeat(coldplate_ipc::aquaero::LONGEST_NAME + 1);
    for (serial, key, name) in [
        (OTHER, "temp1", "A"),
        ("", "temp1", "A"),
        (FIRST, "temp17", "A"),
        (FIRST, "temp1", long.as_str()),
    ] {
        let reply = rename(&mut f, serial, key, name).reply;
        assert!(matches!(reply[..], [Event::Failed { .. }]));
    }
    assert!(f.session.config.aquaero_names.is_empty());
}
