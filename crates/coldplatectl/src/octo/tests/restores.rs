use coldplate_proto::octo::TemperatureSensor;

use super::*;

#[test]
fn a_restored_offset_asks_for_a_pump_only_an_older_service_knows() {
    let mut before = blank_settings();
    let fan = Fan::from_number(8).unwrap();
    before.set_mode(fan, FanMode::Curve).unwrap();
    before.set(Setting::Source(fan), 0).unwrap();
    let mut wanted = before.clone();
    let sensor = TemperatureSensor::new(0).unwrap();
    wanted
        .set(Setting::TemperatureOffset(sensor), -1000)
        .unwrap();
    let mut marks = vec![None; Fan::COUNT];
    marks[7] = Some(true);
    for force in [false, true] {
        let stream = service_with_marks(&before, &blank_names(), marks.clone(), &[Event::Done]);
        let mut service = hello_then(stream, coldplate_ipc::OCTO_OFFSET_REVIEW_SINCE - 1);
        let pumps =
            (!force).then(|| pumps_from(&["[pump_outputs.\"12345-00042\"]\nfan8 = false\n"]));
        let lifted = Lifted {
            pumps: force,
            alarms: true,
            unknown_bytes: false,
        };
        let restored = restore_through(
            &mut service,
            Path::new("feature-03.bin"),
            &wanted,
            pumps,
            true,
            lifted,
        );
        let requests = sent(service);
        if force {
            restored.unwrap();
            assert!(matches!(requests[..], [_, Request::ApplyOcto { .. }]));
        } else {
            let refused = restored.unwrap_err().to_string();
            assert!(refused.contains("--force"), "{refused}");
            assert_eq!(requests, [Request::Subscribe]);
        }
    }
}
