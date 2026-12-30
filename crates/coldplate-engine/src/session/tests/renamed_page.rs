use super::*;

fn show(page: &str) -> Deed {
    Deed::ShowPage { page: page.into() }
}

fn put(page: &str) -> Deed {
    Deed::DesktopPage { page: page.into() }
}

fn with_pages() -> Fixture {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[0].name = "Loop".into();
    profiles.profiles[0].actions = vec![device_profile(2), put("Loop"), show("Loop (2)")];
    profiles.profiles[1].actions = vec![show("Fans"), show("Loop"), put("")];
    profiles.profiles[2].actions = vec![Deed::Press {
        input: "Loop".into(),
        control: "Loop".into(),
    }];
    profiles.rules = vec![coldplate_ipc::AutoRule {
        profile: 2,
        conditions: vec![coldplate_ipc::RuleCondition::Interval {
            total: 600,
            start: 60,
            active: 120,
        }],
    }];
    assert_eq!(
        handle(&mut f, Request::SetGlobalProfiles { profiles }).reply,
        [Event::Done]
    );
    let hotkeys = [("one", vec![put("Fans")]), ("two", vec![put("Loop")])]
        .map(|(id, actions)| Hotkey {
            id: id.into(),
            name: format!("Loop {id}"),
            keys: "CTRL+ALT+1".into(),
            actions,
            reading: String::new(),
        })
        .to_vec();
    assert_eq!(
        handle(&mut f, Request::SetHotkeys { hotkeys }).reply,
        [Event::Done]
    );
    f.port.log.clear();
    f
}

fn rename(f: &mut Fixture, from: &str, to: &str) -> Outcome {
    let (from, to) = (from.into(), to.into());
    handle(f, Request::RenameOverviewPage { from, to })
}

#[test]
fn a_renamed_page_changes_only_its_name_in_the_stored_actions() {
    let mut f = with_pages();
    let stored = |f: &Fixture| {
        ["automation.json", "engine.toml", "accounts.json"]
            .map(|file| std::fs::read_to_string(f.config_path.with_file_name(file)).unwrap())
    };
    let before = stored(&f);
    assert_eq!(before[0].matches("\"page\": \"Loop\"").count(), 3);
    let outcome = rename(&mut f, "Loop", "Cooling");
    assert_eq!(outcome.reply, [Event::Done]);
    let after = stored(&f);
    assert_eq!(after[1..], before[1..]);
    let renamed = before[0].replace("\"page\": \"Loop\"", "\"page\": \"Cooling\"");
    assert_eq!(after[0], renamed);

    rename(&mut f, "Cooling", "Loop");
    assert_eq!(stored(&f), before);
}

#[test]
fn a_renamed_page_runs_nothing_and_leaves_rounds_and_hotkeys_alone() {
    let mut f = with_pages();
    f.session.runtime.go_on_from(Some(123));
    f.session.set_hotkeys_bound(true);
    let active = f.session.active_profile;
    let outcome = rename(&mut f, "Loop", "Cooling");
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(f.session.runtime.rounds_from(), Some(123));
    assert_eq!(f.session.active_profile, active);
    assert!(f.port.log.is_empty());
    assert!(f.done.borrow().is_empty());
    assert!(matches!(
        outcome.broadcast.as_slice(),
        [
            Event::GlobalProfiles { .. },
            Event::Hotkeys { bound: true, .. }
        ]
    ));

    let profiles = f.session.config.play.profiles.clone();
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    assert_eq!(f.session.runtime.rounds_from(), None);
}

#[test]
fn a_renamed_page_keeps_what_another_window_changed_just_before() {
    let mut f = with_pages();
    let mut profiles = f.session.config.play.profiles.clone();
    profiles.profiles[1].name = "Night".into();
    profiles.profiles[3].actions = vec![put("Loop")];
    f.session.handle_from(
        7,
        Request::SetGlobalProfiles {
            profiles: profiles.clone(),
        },
        Some(&mut f.port),
        None,
        f.start,
    );
    rename(&mut f, "Loop", "Cooling");
    profiles.profiles[0].actions[1] = put("Cooling");
    profiles.profiles[1].actions[1] = show("Cooling");
    profiles.profiles[3].actions = vec![put("Cooling")];
    assert_eq!(f.session.config.play.profiles, profiles);
}

#[test]
fn a_page_no_action_names_saves_nothing_and_a_failed_save_changes_nothing() {
    let mut f = with_pages();
    let kept = f.session.config.play.clone();
    std::fs::remove_file(&f.config_path).unwrap();
    for (from, to) in [("Pump", "Cooling"), ("loop", "Cooling"), ("Loop", "Loop")] {
        let outcome = rename(&mut f, from, to);
        assert_eq!(outcome.reply, [Event::Done]);
        assert!(outcome.broadcast.is_empty());
    }
    assert!(!f.config_path.exists());
    for (from, to) in [("", "Cooling"), ("Loop", "")] {
        assert!(matches!(
            rename(&mut f, from, to).reply.as_slice(),
            [Event::Failed { .. }]
        ));
    }

    std::fs::create_dir_all(f.config_path.join("in the way")).unwrap();
    let outcome = rename(&mut f, "Loop", "Cooling");
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
    assert!(outcome.broadcast.is_empty());
    assert_eq!(f.session.config.play, kept);
}

#[test]
fn settings_with_an_action_this_version_does_not_know_are_not_read_or_changed() {
    let f = with_pages();
    let automation = f.config_path.with_file_name("automation.json");
    let text = std::fs::read_to_string(&automation).unwrap();
    let newer = text.replacen("\"show-page\"", "\"something-newer\"", 1);
    assert_ne!(newer, text);
    std::fs::write(&automation, &newer).unwrap();
    assert!(Config::load_or_default(&f.config_path).is_err());
    assert_eq!(std::fs::read_to_string(&automation).unwrap(), newer);
}
