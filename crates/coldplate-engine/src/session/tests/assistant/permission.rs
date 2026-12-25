use super::*;

#[test]
fn only_new_actions_take_a_global_profile_from_home_assistant() {
    let mut f = remote_fixture();
    sample_report(&mut f, 1, &status_report());
    let entry = |f: &Fixture| f.session.config.accounts.home_assistant["demo"].clone();
    let mut access = entry(&f).access;
    access.profiles.insert(2);
    let settings = coldplate_ipc::HomeAssistantSwitches {
        on: true,
        access: Box::new(access),
        ..Default::default()
    };
    let granted = handle(&mut f, Request::SetHomeAssistant { settings });
    assert_eq!(granted.reply, [Event::Done]);
    assert_eq!(feed(&mut f, 1, "remote/room").reply, [Event::Done]);
    let room = serde_json::json!({"do": "feed-value", "seen": 1,
        "values": {"host/remote/room": {"value": 21.5, "unit": "celsius"}}});
    assistant_command(&mut f, room);
    let sent = |f: &mut Fixture, time| {
        sample_report(f, time, &status_report());
        f.port.sent.last().unwrap()[0]
    };
    let fed = Some(SoftwareSensorValue::Temperature(Temperature(2150)));
    assert_eq!(sent(&mut f, 2), fed);
    let change = |f: &mut Fixture, change: fn(&mut coldplate_ipc::GlobalProfile)| {
        let mut profiles = f.session.config.play.profiles.clone();
        change(&mut profiles.profiles[1]);
        let reply = handle(f, Request::SetGlobalProfiles { profiles }).reply;
        assert_eq!(reply, [Event::Done]);
    };

    change(&mut f, |profile| {
        profile.name = "Quiet".into();
        profile.colour = Some(0x4C9A5A);
        profile.icon = "moon".into();
    });
    assert!(entry(&f).access.profiles.contains(&2));
    assert_eq!(sent(&mut f, 3), fed);

    change(&mut f, |profile| {
        profile.actions = vec![Deed::ShowPage {
            page: "overview".into(),
        }];
    });
    assert!(!entry(&f).access.profiles.contains(&2));
}
