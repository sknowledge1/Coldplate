use super::*;

pub(super) fn report() -> Vec<u8> {
    let mut report: Vec<u8> = (0..SETTINGS_REPORT_LEN)
        .map(|i| (i * 7 % 251) as u8)
        .collect();
    report[0] = SETTINGS_REPORT_ID;
    report[OUTPUT_MODE_OFFSETS[0]] = MODE_SPEED;
    report[OUTPUT_MODE_OFFSETS[1]] = MODE_PWM;
    report[OUTPUT_MODE_OFFSETS[2]] = MODE_POWER;
    report[OUTPUT_MODE_OFFSETS[3]] = MODE_POWER;
    report
}

pub(super) fn changed(before: &Settings, after: &Settings) -> Vec<(usize, u8)> {
    before
        .as_report()
        .iter()
        .zip(after.as_report())
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(offset, (_, &b))| (offset, b))
        .collect()
}

pub(super) fn fan_preset_report() -> Vec<u8> {
    let mut bytes = report();
    bytes[1..3].copy_from_slice(&1200u16.to_be_bytes());
    for index in 0..12 {
        let block = 0x20C + 20 * index;
        bytes[block + 4..block + 8].copy_from_slice(&[0, 0, 0x27, 0x10]);
        bytes[block + 16..block + 18].copy_from_slice(&[0xFF, 0xFF]);
    }
    bytes[0x22F] = MODE_POWER;
    bytes[0x230..0x232].copy_from_slice(&[0, 0x7B]);
    bytes[0x24C..0x24E].copy_from_slice(&2000u16.to_be_bytes());
    bytes[0x257] = MODE_PWM;
    bytes[0x258..0x25A].copy_from_slice(&[0, 0x5C]);
    bytes[0x26C..0x26E].copy_from_slice(&[0, 0x59]);
    bytes[0x55C..0x55E].copy_from_slice(&[0x13, 0x88]);
    bytes[0x59A..0x59C].copy_from_slice(&[0x13, 0x88]);
    bytes
}

pub(super) fn descriptor(settings_count: u16, command_count: u16) -> Vec<u8> {
    let mut bytes = hex(
        "0600ff0901a1018501150026ff007508966603090181028503150026ff007508\
         960700090181028504150026ff007508964108090191028506150026ff007508\
         960600090191028507150026ff0075089610000901910285089640080900b202\
         01850a150026ff007508961b0009019102850b96920a0900b20201850915002\
         6ff007508960d0409019102850c150026ff007508960d0409018102c0",
    );
    let mut patch = |pattern: [u8; 3], count: u16| {
        let at = bytes.windows(3).position(|w| w == pattern).unwrap();
        bytes[at + 1..at + 3].copy_from_slice(&count.to_le_bytes());
    };
    patch([0x96, 0x92, 0x0a], settings_count);
    patch([0x96, 0x06, 0x00], command_count);
    bytes
}

pub(super) fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn a_report_unlike_structure_1200_is_refused() {
    let mut short = report();
    short.truncate(1025);
    assert_eq!(
        Settings::from_report(&short),
        Err(SettingsError::WrongLength {
            expected: 2707,
            found: 1025
        })
    );
}

#[test]
fn issue_144_local_and_aquabus_fans_keep_their_controllers_and_curve_points() {
    let mut report = vec![0; SETTINGS_REPORT_LEN];
    report[..3].copy_from_slice(&[0x0B, 0x04, 0xB0]);
    report[0x21C..0x21E].copy_from_slice(&[0x00, 0x5C]);
    report[0x230..0x232].copy_from_slice(&[0x00, 0x5D]);
    report[0x244..0x246].copy_from_slice(&[0x00, 0x40]);
    report[0x258..0x25A].copy_from_slice(&[0xFF, 0xFF]);
    report[0x26C..0x26E].copy_from_slice(&[0x00, 0x59]);
    report[0x280..0x282].copy_from_slice(&[0x00, 0x59]);
    report[0x294..0x296].copy_from_slice(&[0x00, 0x59]);
    report[0x2A8..0x2AA].copy_from_slice(&[0x00, 0x41]);
    report[0x59C..0x5A0].copy_from_slice(&[0x00, 0x10, 0x03, 0x20]);
    report[0x5AC..0x5B0].copy_from_slice(&[0x00, 0x11, 0x05, 0x14]);
    report[0x177..0x17C].copy_from_slice(&hex("01 13 88 01 2c"));
    report[0x660..0x668].copy_from_slice(&hex("00 15 22 f1 07 d0 09 e2"));
    report[0x682..0x688].copy_from_slice(&hex("27 10 07 d0 09 e5"));
    report[0x6A2..0x6A4].copy_from_slice(&hex("27 10"));

    let controls = Settings::from_report(&report).unwrap().controls().unwrap();
    let outputs = controls.outputs;
    assert_eq!(outputs.map(|output| output.id), [0x5C, 0x5D, 0x40, 0xFFFF]);
    let Controller::Pid {
        number,
        source,
        target,
    } = outputs[2].controller
    else {
        panic!("output 3 follows a PID controller");
    };
    assert_eq!(number, 1);
    assert_eq!(
        TemperatureSource::from_raw(source),
        Some(TemperatureSource::Software(1))
    );
    assert_eq!(target, Some(800));
    let curve = Controller::Curve {
        number: 2,
        source: 0x15,
        start: Some(8945),
    };
    assert_eq!(controls.aquabus[..3], [curve; 3]);
    assert_eq!(
        controls.aquabus[3],
        Controller::Pid {
            number: 2,
            source: 0x11,
            target: Some(1300),
        }
    );
    let curve = controls.curves[1];
    assert_eq!(curve.source, 0x15);
    assert_eq!(curve.start, Some(8945));
    for (index, temperature, power) in [(0, 2000, 2000), (1, 2530, 2533), (15, 10000, 10000)] {
        assert_eq!(curve.points[index].temperature, Some(temperature));
        assert_eq!(curve.points[index].power, power);
    }
    let sensor = controls.software[0];
    assert_eq!(sensor.state, 1);
    assert_eq!(sensor.fallback, Some(5000));
    assert_eq!(sensor.timeout, 300);
}

pub(super) fn put_word(report: &mut [u8], offset: usize, word: u16) {
    report[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
}
