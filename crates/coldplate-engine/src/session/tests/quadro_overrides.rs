use std::collections::BTreeMap;

use coldplate_ipc::FanOverride;
use coldplate_proto::quadro::{Fan, Override, Overrides, STRIP_CHANNEL};

use super::super::quadro_overrides::Held;
use super::*;

const SERIAL: &str = "00000-00004";

fn set(channel: u8, settings: FanOverride) -> Request {
    Request::SetQuadroOverride {
        serial: SERIAL.into(),
        channel,
        settings,
    }
}

fn typed(input_offset: f64, output_offset: f64, output_scale: f64) -> FanOverride {
    FanOverride {
        input_offset,
        output_offset,
        output_scale,
        ..FanOverride::default()
    }
}

fn link(channel: u8) -> Request {
    Request::LinkQuadroOverride {
        serial: SERIAL.into(),
        channel,
        name: "Front".into(),
        input_offset: false,
        output_offset: true,
        output_scale: true,
    }
}

fn wanted(f: &mut Fixture, cpu: Option<i64>) -> Option<Overrides> {
    let host = vec![cpu, Some(4000), None, None];
    f.session.sample(100, None, host, None).unwrap();
    f.session.quadro_overrides(SERIAL).copied()
}

fn version(f: &Fixture) -> u64 {
    let text = std::fs::read(f.config_path.with_file_name("automation.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&text).unwrap();
    saved["version"].as_u64().unwrap()
}

fn is_refused(outcome: &Outcome) -> bool {
    matches!(outcome.reply[..], [Event::Failed { .. }])
}

#[test]
fn typed_overrides_are_kept_for_one_quadro_and_forgotten_once_it_is_neutral_again() {
    let mut f = fixture();
    let outcome = handle(&mut f, set(1, typed(5.5, -7.5, 1.25)));
    assert_eq!(outcome.reply, [Event::Done], "asks nothing");
    assert!(matches!(
        &outcome.broadcast[..],
        [Event::QuadroOverrides { overrides, sent: None, .. }] if overrides.len() == 5
    ));
    assert_eq!(
        handle(&mut f, set(5, typed(3.0, 3.0, 0.5))).reply,
        [Event::Done]
    );
    assert_eq!(version(&f), 14);
    f.session.config = Config::load_or_default(&f.config_path).unwrap();

    let mut expected = Overrides::default();
    expected[0] = Override {
        input_offset: 550,
        output_offset: -750,
        output_scale: 1250,
    };
    expected[STRIP_CHANNEL].output_scale = 500;
    assert_eq!(wanted(&mut f, None), Some(expected));
    assert!(f.session.quadro_overrides("00000-00005").is_none());

    for channel in [1, 5] {
        handle(&mut f, set(channel, FanOverride::default()));
    }
    assert_eq!(
        wanted(&mut f, None),
        Some(Overrides::default()),
        "sent first"
    );
    let mut held = Held {
        sent: Some(expected),
        reported: None,
    };
    let holds = |held| BTreeMap::from([(SERIAL.to_owned(), held)]);
    assert_eq!(f.session.quadros_hold(holds(held)).len(), 1);
    assert_eq!(f.session.config.play.quadro_overrides.len(), 1);
    held.sent = Some(Overrides::default());
    held.reported = Some([Override::NONE; Fan::COUNT]);
    let events = f.session.quadros_hold(holds(held));
    assert!(matches!(
        &events[..],
        [Event::QuadroOverrides { sent: Some(sent), reported: Some(reported), .. }]
            if sent.len() == 5 && reported.len() == 4
    ));
    assert!(f.session.quadros_hold(holds(held)).is_empty(), "no change");
    assert!(f.session.config.play.quadro_overrides.is_empty());
    assert_eq!(version(&f), 13, "older versions read it again");
}

#[test]
fn an_override_of_a_quadro_refuses_what_it_cannot_send() {
    let mut f = fixture();
    let from = |source: &str| FanOverride {
        linked: true,
        output_source: source.into(),
        ..FanOverride::default()
    };
    for (channel, settings) in [
        (0, typed(0.0, 1.0, 1.0)),
        (6, typed(0.0, 1.0, 1.0)),
        (1, typed(100.5, 0.0, 1.0)),
        (1, typed(0.0, -101.0, 1.0)),
        (1, typed(0.0, 0.0, 10.5)),
        (1, typed(f64::NAN, 0.0, 1.0)),
        (1, from("host/output/one")),
        (1, from(&"x".repeat(201))),
    ] {
        let outcome = handle(&mut f, set(channel, settings.clone()));
        assert!(is_refused(&outcome), "{channel} {settings:?}");
    }
    assert!(f.session.config.play.quadro_overrides.is_empty());

    f.session.config.service.monitor.quadro = false;
    assert!(is_refused(&handle(&mut f, set(1, typed(0.0, 1.0, 1.0)))));
}

#[test]
fn a_linked_override_follows_its_input_values_and_lets_go_when_nobody_updates_them() {
    let mut f = fixture();
    assert_eq!(handle(&mut f, link(4)).reply, [Event::Done]);
    let inputs = &f.session.config.play.inputs;
    let names: Vec<_> = inputs.iter().map(|input| &*input.name).collect();
    assert_eq!(
        names,
        ["QUADRO.Front.Output offset", "QUADRO.Front.Output scale"]
    );
    assert!(inputs.iter().all(|input| input.id.len() <= 32));
    assert_eq!(handle(&mut f, link(5)).reply, [Event::Done]);
    assert_eq!(f.session.config.play.inputs.len(), 3, "only the scale");
    assert_eq!(handle(&mut f, link(4)).reply, [Event::Done]);
    assert_eq!(f.session.config.play.inputs.len(), 3, "not made twice");
    assert_eq!(
        wanted(&mut f, None),
        Some(Overrides::default()),
        "as they start"
    );

    let linked = FanOverride {
        linked: true,
        output_source: "host/hwmon/cpu/temp1".into(),
        ..FanOverride::default()
    };
    let shifted = FanOverride {
        linked: true,
        input_source: "host/hwmon/cpu/temp1".into(),
        ..FanOverride::default()
    };
    handle(&mut f, set(1, linked));
    handle(&mut f, set(2, typed(-10.0, -20.0, 1.0)));
    handle(&mut f, set(3, shifted));
    let now = wanted(&mut f, Some(-4000)).unwrap();
    assert_eq!((now[0].output_offset, now[1].output_offset), (-4000, -2000));
    assert_eq!((now[1].input_offset, now[2].input_offset), (-1000, -4000));
    let released = f.session.quadro_release(SERIAL, now);
    assert_eq!(released[0], Override::NONE, "nothing updates it any more");
    assert_eq!(released[1], now[1], "typed ones stay");
    assert_eq!(released[2], Override::NONE, "a cooler input slows it too");
    let warmer = wanted(&mut f, Some(4000)).unwrap();
    assert_eq!(warmer[2].input_offset, 4000);
    assert_eq!(f.session.quadro_release(SERIAL, warmer), warmer);
    let lost = wanted(&mut f, None).unwrap();
    assert_eq!(lost[0], Override::NONE);
}
