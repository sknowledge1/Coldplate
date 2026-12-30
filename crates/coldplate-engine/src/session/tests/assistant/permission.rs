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

fn allowed(f: &mut Fixture, key: u8, profiles: GlobalProfiles) {
    let reply = handle(f, Request::SetGlobalProfiles { profiles }).reply;
    assert_eq!(reply, [Event::Done]);
    let accounts = &mut f.session.config.accounts.home_assistant;
    let entry = accounts.get_mut("demo").unwrap();
    entry.access.profiles.insert(key);
}

fn still_allowed(f: &Fixture) -> Vec<u8> {
    let entry = &f.session.config.accounts.home_assistant["demo"];
    entry.access.profiles.iter().copied().collect()
}

#[test]
fn a_new_name_needs_no_octo_to_keep_the_permission() {
    let mut f = remote_fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(2)];
    allowed(&mut f, 2, profiles.clone());
    f.session.disconnected();
    profiles.profiles[1].name = "Quiet".into();
    let named = profiles.clone();
    let reply = handle(&mut f, Request::SetGlobalProfiles { profiles: named }).reply;
    assert_eq!(reply, [Event::Done]);
    assert_eq!(still_allowed(&f), [2]);

    profiles.profiles[1].actions = vec![device_profile(3)];
    let reply = handle(&mut f, Request::SetGlobalProfiles { profiles }).reply;
    assert_eq!(reply, [Event::Done]);
    assert!(still_allowed(&f).is_empty());
}

#[test]
fn a_removed_profile_leaves_its_permission_to_no_other() {
    let mut f = remote_fixture();
    let mut profiles = GlobalProfiles::default();
    for name in ["Fifth", "Sixth"] {
        profiles.profiles.push(coldplate_ipc::GlobalProfile {
            name: name.into(),
            ..Default::default()
        });
    }
    allowed(&mut f, 5, profiles);
    let reply = handle(&mut f, Request::RemoveGlobalProfile { profile: 5 }).reply;
    assert_eq!(reply, [Event::Done]);
    assert_eq!(f.session.config.play.profiles.profiles[4].name, "Sixth");
    assert!(still_allowed(&f).is_empty());
}

#[test]
fn a_renamed_page_leaves_the_profile_with_home_assistant() {
    let mut f = remote_fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![Deed::ShowPage {
        page: "Loop".into(),
    }];
    allowed(&mut f, 2, profiles.clone());
    let accounts = f.session.config.accounts.clone();
    let rename = Request::RenameOverviewPage {
        from: "Loop".into(),
        to: "Cooling".into(),
    };
    assert_eq!(handle(&mut f, rename).reply, [Event::Done]);
    profiles.profiles[1].actions = vec![Deed::ShowPage {
        page: "Cooling".into(),
    }];
    assert_eq!(f.session.config.play.profiles, profiles);
    assert_eq!(f.session.config.accounts, accounts);
    let stored = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(stored.accounts, accounts);

    profiles.profiles[1].name = "Quiet".into();
    let reply = handle(&mut f, Request::SetGlobalProfiles { profiles }).reply;
    assert_eq!(reply, [Event::Done]);
    assert_eq!(still_allowed(&f), [2]);
}

#[test]
fn removing_an_octo_says_that_home_assistant_loses_a_profile() {
    let mut f = remote_fixture();
    let serial = octo().serial;
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].name = "Quiet".into();
    profiles.profiles[1].actions = vec![Deed::DeviceProfile {
        profile: 2,
        serial: serial.clone(),
    }];
    allowed(&mut f, 2, profiles);
    f.session.disconnected();
    let remove = |review| Request::RemoveOcto {
        serial: serial.clone(),
        review,
    };
    let reply = handle(&mut f, remove(None)).reply;
    let [Event::OctoRemoval { removal }, Event::Done] = reply.as_slice() else {
        panic!("{reply:?}");
    };
    assert_eq!(removal.home_assistant, ["Quiet"]);
    assert!(removal.question().contains("Home Assistant"));
    assert_eq!(still_allowed(&f), [2]);
    let reply = handle(&mut f, remove(Some(removal.review.clone()))).reply;
    assert_eq!(reply, [Event::Done]);
    assert!(still_allowed(&f).is_empty());
}
