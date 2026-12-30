use coldplate_ipc::quadro::{Feed, Feeds, Target};

use super::*;

const WARNING: &str = "only its own value comes back";

fn target() -> Target {
    Target {
        serial: "00000-00004".into(),
        firmware: 1033,
        profile: Some(1),
        demo: false,
    }
}

fn echo(sources: &[&str]) -> Request {
    let mut blocks: Vec<Block> = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        blocks.push(Block::new(
            index as u32 + 1,
            Kind::source((*source).to_owned()),
            0.0,
            0.0,
        ));
    }
    let mut most = Block::new(10, Kind::Larger, 0.0, 0.0);
    most.inputs = (1..=sources.len() as u32)
        .map(|from| Input::From { from })
        .collect();
    let mut out = Block::new(11, Kind::Out, 0.0, 0.0);
    out.inputs = vec![Input::From { from: 10 }];
    blocks.extend([most, out]);
    Request::SetVirtualSensors {
        protocol: PROTOCOL,
        sensors: vec![VirtualSensor {
            id: "echo".into(),
            name: "Echo".into(),
            active: true,
            unit: Unit::Celsius,
            keep: false,
            graph: Graph { blocks },
        }],
    }
}

fn soft1_reads_23_5() -> Vec<u8> {
    let mut report = status_report();
    report[0x45..0x47].copy_from_slice(&2350u16.to_be_bytes());
    report[0x65] = 3;
    report
}

fn refused(outcome: &Outcome) -> bool {
    matches!(&outcome.reply[..], [Event::Failed { message }] if message.contains("its own value back"))
}

fn sent(f: &mut Fixture, time: u64, host: Vec<Option<i64>>) -> Option<SoftwareSensorValue> {
    f.session
        .sample(time, Some(&soft1_reads_23_5()), host, Some(&mut f.port))
        .unwrap();
    f.port.sent.last().unwrap()[0]
}

#[test]
fn an_octo_software_sensor_cannot_be_given_its_own_value() {
    let mut f = fixture();
    assert_eq!(handle(&mut f, echo(&["octo/soft1"])).reply, [Event::Done]);
    assert!(refused(&feed(&mut f, 1, "virtual/echo")));
    assert_eq!(feed(&mut f, 2, "virtual/echo").reply, [Event::Done]);

    let mut f = fixture();
    handle(&mut f, echo(&["octo/sensor1"]));
    assert_eq!(feed(&mut f, 1, "virtual/echo").reply, [Event::Done]);
    assert!(refused(&handle(
        &mut f,
        echo(&["octo/sensor1", "octo/soft1"])
    )));
    assert_eq!(f.port.log, ["write names", "save"]);
}

#[test]
fn a_loop_through_a_quadro_is_refused_whichever_link_comes_last() {
    let quadro = crate::quadro::sensors(&target().serial)
        .find(|sensor| sensor.id.ends_with("/soft1"))
        .unwrap();
    let other = crate::quadro::sensors(&target().serial)
        .find(|sensor| sensor.id.ends_with("/temp1"))
        .unwrap();
    let start = || {
        let mut f = fixture();
        f.session.hardware[0] = quadro.clone();
        f.session.hardware[1] = other.clone();
        f.session.sensors_changed();
        f
    };
    let to_quadro = |f: &Fixture| {
        let slots = f
            .session
            .config
            .quadro_feeds
            .first()
            .map_or(Vec::new(), |set| set.slots.clone());
        let source = Feed {
            sensor: 1,
            source: "virtual/echo".into(),
            thousandths: 1000,
            offset_hundredths: 0,
        };
        Feeds {
            target: target(),
            slots,
        }
        .change(1, Some(source))
    };

    let mut f = start();
    handle(&mut f, echo(&["octo/soft1"]));
    assert_eq!(feed(&mut f, 1, &quadro.id).reply, [Event::Done]);
    let last = to_quadro(&f);
    assert!(refused(&handle(&mut f, last)));

    let mut f = start();
    handle(&mut f, echo(&["octo/soft1"]));
    let request = to_quadro(&f);
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(feed(&mut f, 2, &quadro.id).reply, [Event::Done]);
    assert_eq!(feed(&mut f, 1, &other.id).reply, [Event::Done]);
    assert!(refused(&feed(&mut f, 1, &quadro.id)));

    let mut f = start();
    handle(&mut f, echo(&["octo/sensor1"]));
    assert_eq!(feed(&mut f, 1, &quadro.id).reply, [Event::Done]);
    let request = to_quadro(&f);
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert!(refused(&handle(&mut f, echo(&["octo/soft1"]))));
}

#[test]
fn a_saved_loop_sends_a_value_only_while_another_reading_feeds_it() {
    let saved = |sources: &[&str]| {
        let mut f = fixture();
        handle(&mut f, echo(sources));
        f.session.config.software_sensors[0] = Some("virtual/echo".into());
        f
    };
    let mut f = saved(&["octo/soft1"]);
    assert_eq!(sent(&mut f, 1, vec![]), None);
    assert_eq!(sent(&mut f, 2, vec![]), None);
    let log = fs::read_to_string(f.session.folders.events.join("events.log")).unwrap();
    assert_eq!(log.matches(WARNING).count(), 1);
    assert_eq!(
        handle(
            &mut f,
            Request::SetSoftwareSensor {
                sensor: 1,
                source: None,
                confirmed: false
            }
        )
        .reply,
        [Event::Done]
    );

    let mut f = saved(&["octo/soft1", "host/hwmon/cpu/temp1"]);
    let held = Some(SoftwareSensorValue::Temperature(Temperature(2350)));
    assert_eq!(sent(&mut f, 1, vec![Some(2000)]), held);
    assert_eq!(sent(&mut f, 2, vec![None]), None);
    assert_eq!(sent(&mut f, 3, vec![Some(2000)]), held);
}
