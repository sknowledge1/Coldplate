use super::*;

#[test]
fn unresolved_alarm_keeps_the_open_controller_and_its_overrides() {
    for (due, offline) in [(false, false), (true, false), (true, true)] {
        let mut f = second_octo_with_fan1_override();
        handle(&mut f, set("alarm.fan8", 1));
        f.session.save_now(&mut f.port).unwrap();
        let mut status = holding(&f, &fan1_raised(), 120);
        status.alarms_seen.0 = FAN8_ALARM;
        sample_report(&mut f, 3, &status.to_report());
        if due {
            handle(&mut f, set("fan8.power", 500));
        }
        let start = f.start;
        assert_eq!(forget_fan8(&mut f, false, start).reply, [Event::Done]);
        assert_eq!(alarm_flags(&f.port), [0, 0]);
        f.port.writes.clear();
        let code = shown_code(&f);
        let result = switch(&mut f, Some(code));
        not_switched(&f, &result);
        assert_eq!(f.session.config.service.octo.as_deref(), Some(OPEN));
        if offline {
            f.session.disconnected();
            assert!(switch(&mut f, None).reply.contains(&Event::Done));
            assert!(f.port.writes.is_empty());
            assert!(f.session.state.stored.alarms_off.contains_key(OPEN));
            assert!(f.session.parked_saves.contains_key(OPEN));
            continue;
        }
        let clear = holding(&f, &fan1_raised(), 130).to_report();
        sample_report(&mut f, 4, &clear);
        assert_eq!(alarm_flags(&f.port), [0, 0x80]);
        f.session.save_now(&mut f.port).unwrap();
        f.port.writes.clear();
        let code = shown_code(&f);
        assert!(switch(&mut f, Some(code)).reply.contains(&Event::Done));
        assert_eq!(f.port.writes, [DeviceWrite::Overrides(NEUTRAL)]);
    }
}
