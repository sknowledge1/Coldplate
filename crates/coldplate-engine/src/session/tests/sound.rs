use super::*;

fn heard(left: f64, right: f64, both: f64) -> crate::audio::Frame {
    let peak = |decibels: f64| 10f64.powf(decibels / 20.0);
    crate::audio::Frame {
        left: peak(left),
        right: peak(right),
        both: peak(both),
        bands: [-120.0; 24],
    }
}

fn send_sound_at(f: &mut Fixture, frame: &crate::audio::Frame, millis: u64) {
    let now = f.start + Duration::from_millis(millis);
    f.session.send_sound(Some((frame, now)), &mut f.port, now);
}

#[test]
fn each_sound_controller_gets_the_level_of_its_source_in_its_slot_every_32_ms() {
    let mut f = fixture();
    listening(
        &mut f,
        &[
            (1, Effect::SoundBars),
            (2, Effect::SoundFlash),
            (3, Effect::RotatingRainbow),
            (4, Effect::SoundSlider),
            (12, Effect::SoundShift),
        ],
    );
    for (led, source) in [
        (2, SoundSource::Left),
        (4, SoundSource::None),
        (12, SoundSource::Right),
    ] {
        let outcome = handle(&mut f, Request::SetSoundSource { led, source });
        assert_eq!(outcome.reply, [Event::Done]);
    }
    let frame = heard(-5.2034, -12.474, -11.224);
    send_sound_at(&mut f, &frame, 0);
    send_sound_at(&mut f, &frame, 20);
    send_sound_at(&mut f, &frame, 32);
    assert_eq!(f.port.sound.len(), 2);
    for packet in &f.port.sound {
        assert_eq!(packet[0], [191, 0, 0, 0]);
        assert!(packet[1][0] > 0);
        assert_eq!(packet[1][1..], [0; 3]);
        assert_eq!(packet[2..11], [[0; 4]; 9]);
        assert!(packet[11][0] > 0);
        assert_eq!(packet[11][1..], [184, 0, 0]);
    }

    let saved = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(saved.sound_sources, f.session.config.sound_sources);

    let old = std::fs::read_to_string(&f.config_path).unwrap();
    let legacy = old.replace(r#"["left", "none", "none", "none"]"#, r#""left""#);
    assert_ne!(old, legacy);
    std::fs::write(&f.config_path, legacy).unwrap();
    f.session.config = Config::load_or_default(&f.config_path).unwrap();
    send_sound_at(&mut f, &frame, 64);
    assert_eq!(f.port.sound[2][1][1..], [0; 3]);
    assert!(f.port.sound[2][1][0] > 0);
}

#[test]
fn sound_inputs_follow_the_recorded_order_and_hidden_ones_cannot_leak_into_shift_or_bars() {
    let mut f = fixture();
    listening(
        &mut f,
        &[
            (1, Effect::SoundFlash),
            (2, Effect::SoundSlider),
            (3, Effect::SoundShift),
        ],
    );
    use SoundSource::{Filter, Left, Right};
    for (led, slot, source) in [
        (1, 0, Left),
        (1, 1, Right),
        (1, 2, Filter(10)),
        (1, 3, Filter(12)),
        (2, 0, Filter(12)),
        (2, 1, Filter(10)),
        (2, 2, Right),
        (2, 3, Left),
        (3, 0, Right),
        (3, 2, Left),
    ] {
        let outcome = handle(&mut f, Request::SetSoundInput { led, slot, source });
        assert_eq!(outcome.reply, [Event::Done]);
    }
    let saved = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(saved.sound_sources, f.session.config.sound_sources);
    let mut frame = heard(-5.2034, -200.0, -11.224);
    frame.bands[0] = -11.5;
    for n in 0..=100 {
        send_sound_at(&mut f, &frame, 32 * n);
    }
    let first = f.port.sound.first().unwrap();
    assert_eq!(first[0][2], 255);
    assert_eq!(first[1][1], 255);
    let last = f.port.sound.last().unwrap();
    assert_eq!(
        last[..3],
        [[255, 0, 0, 0], [0, 0, 0, 255], [0, 0, 255, 225]]
    );

    listening(&mut f, &[(1, Effect::SoundShift)]);
    frame.right = frame.left;
    send_sound_at(&mut f, &frame, 3232);
    assert_eq!(f.port.sound.last().unwrap()[0], [255, 225, 0, 214]);
    for slot in [1, 3, 255] {
        let outcome = handle(
            &mut f,
            Request::SetSoundInput {
                led: 1,
                slot,
                source: Right,
            },
        );
        assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    }
    listening(&mut f, &[(1, Effect::SoundBars)]);
    send_sound_at(&mut f, &frame, 3264);
    assert_eq!(f.port.sound.last().unwrap()[0], [225, 0, 0, 0]);
}

#[test]
fn silence_sends_49_zero_packets_then_one_every_620_ms_until_sound_returns() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::SoundBars)]);
    let loud = heard(-5.2034, -5.2034, -5.2034);
    let silent = heard(-200.0, -200.0, -200.0);
    send_sound_at(&mut f, &loud, 0);
    for packet in 1..=49 {
        send_sound_at(&mut f, &silent, packet * 32);
    }
    send_sound_at(&mut f, &silent, 50 * 32);
    send_sound_at(&mut f, &silent, 49 * 32 + 619);
    assert_eq!(f.port.sound.len(), 50);
    send_sound_at(&mut f, &silent, 49 * 32 + 620);
    assert_eq!(f.port.sound.len(), 51);
    assert!(
        f.port.sound[1..]
            .iter()
            .all(|levels| *levels == [[0; 4]; 12])
    );

    send_sound_at(&mut f, &loud, 49 * 32 + 700);
    assert_eq!(f.port.sound.len(), 52);
    assert_eq!(f.port.sound[51][0][0], 225);
}

#[test]
fn a_failed_sound_packet_waits_before_retrying_and_does_not_prevent_a_save_at_sleep() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::SoundBars)]);
    let loud = heard(-5.2034, -5.2034, -5.2034);
    f.port.fail_lighting = true;
    send_sound_at(&mut f, &loud, 0);
    send_sound_at(&mut f, &loud, 4999);
    assert_eq!(f.port.sound.len(), 1);
    assert_eq!(
        f.session.sound_due(),
        Some(f.start + Duration::from_secs(5))
    );
    f.port.fail_lighting = false;
    send_sound_at(&mut f, &loud, 5000);
    assert_eq!(f.port.sound.len(), 2);
    assert_eq!(f.port.sound[1][0][0], 225);
    f.port.fail_lighting = true;
    handle(&mut f, set("fan8.power", 500));
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(f.port.sound[2], [[0; 4]; LedController::COUNT]);
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn sound_heard_too_long_ago_sends_silence() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::SoundBars)]);
    let loud = heard(-5.2034, -5.2034, -5.2034);
    let then = f.start;
    let now = then + Duration::from_millis(300);
    f.session.send_sound(Some((&loud, then)), &mut f.port, now);
    assert_eq!(f.port.sound, [[[0; 4]; LedController::COUNT]]);
}

#[test]
fn letting_go_of_sound_sends_one_zero_packet_and_none_without_a_sound_effect() {
    let mut f = fixture();
    let loud = heard(-5.2034, -5.2034, -5.2034);
    listening(&mut f, &[(1, Effect::RotatingRainbow)]);
    send_sound_at(&mut f, &loud, 0);
    assert!(f.port.sound.is_empty());

    listening(&mut f, &[(1, Effect::SoundBars)]);
    send_sound_at(&mut f, &loud, 0);
    let mut service = f.session.config.service.clone();
    service.audio.enabled = false;
    handle(&mut f, Request::SetService { settings: service });
    send_sound_at(&mut f, &loud, 32);
    send_sound_at(&mut f, &loud, 64);
    assert_eq!(f.port.sound.len(), 2);
    assert_eq!(f.port.sound[1], [[0; 4]; LedController::COUNT]);

    listening(&mut f, &[(1, Effect::SoundBars)]);
    send_sound_at(&mut f, &loud, 96);
    f.session.finish(Some(&mut f.port));
    assert_eq!(f.port.sound.len(), 4);
    assert_eq!(f.port.sound[3], [[0; 4]; LedController::COUNT]);
}
