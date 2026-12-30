use super::*;

#[test]
fn a_remote_reading_arrives_and_expires_in_any_order_of_virtual_sensors() {
    let mut f = remote_fixture();
    let sensors = [
        ("last", "host/virtual/middle"),
        ("middle", "host/virtual/room"),
        ("local", "host/virtual/cpu"),
        ("room", "host/remote/room"),
        ("cpu", "host/hwmon/cpu/temp1"),
    ]
    .map(|(id, source)| VirtualSensor {
        id: id.into(),
        name: id.into(),
        active: true,
        unit: Unit::Celsius,
        keep: false,
        graph: graph_of(vec![reading(2, source)]),
    })
    .to_vec();
    assert_eq!(
        handle(
            &mut f,
            Request::SetVirtualSensors {
                sensors,
                protocol: PROTOCOL
            }
        )
        .reply,
        [Event::Done]
    );
    assert_eq!(feed(&mut f, 1, "virtual/last").reply, [Event::Done]);
    let sample = |f: &mut Fixture, time| {
        f.session
            .sample(
                time,
                Some(&status_report()),
                vec![Some(4000)],
                Some(&mut f.port),
            )
            .unwrap();
        (
            f.session.virtual_last.clone(),
            f.port.sent.last().unwrap()[0],
        )
    };
    sample(&mut f, 1);
    let value = serde_json::json!({"do":"feed-value","seen":1,"values":{"host/remote/room":{"value":23.0,"unit":"celsius"}}});
    assert_eq!(assistant_command(&mut f, value)["ok"], true);
    let (room, cpu) = (Some(2300), Some(4000));
    assert_eq!(
        sample(&mut f, 2),
        (
            vec![room, room, cpu, room, cpu],
            Some(SoftwareSensorValue::Temperature(Temperature(2300)))
        )
    );
    f.session.clear_readings();
    assert_eq!(sample(&mut f, 3), (vec![None, None, cpu, None, cpu], None));
}
