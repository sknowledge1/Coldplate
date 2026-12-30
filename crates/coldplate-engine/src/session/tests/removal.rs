use super::*;

const OTHER: &str = "10000-00002";

fn ask(f: &mut Fixture, serial: &str, review: Option<String>) -> Outcome {
    let request = Request::RemoveOcto {
        serial: serial.into(),
        review,
    };
    f.session.handle(request, None, f.start)
}

fn preview(f: &mut Fixture, serial: &str) -> coldplate_ipc::OctoRemoval {
    match ask(f, serial, None).reply.as_slice() {
        [Event::OctoRemoval { removal }, Event::Done] => (**removal).clone(),
        other => panic!("{other:?}"),
    }
}

fn refused(outcome: &Outcome) -> bool {
    outcome.broadcast.is_empty() && matches!(outcome.reply.as_slice(), [Event::Failed { .. }])
}

fn load(profile: u8, serial: &str) -> Deed {
    Deed::DeviceProfile {
        profile,
        serial: serial.into(),
    }
}

fn stored() -> Fixture {
    let mut f = fixture();
    let own = octo().serial;
    let config = &mut f.session.config;
    for serial in [own.as_str(), OTHER] {
        config
            .descriptions
            .insert(serial.into(), format!("Loop {serial}"));
        config
            .pump_marks
            .insert(serial.into(), [(7, true), (1, false)].into());
        let store = ProfileStore::new(&f.session.folders.profiles, serial);
        for profile in 1..=PROFILE_COUNT {
            store.save(profile, f.port.settings.as_report()).unwrap();
        }
        store.rename(2, "Quiet").unwrap();
    }
    let mut profiles = GlobalProfiles {
        automatic: true,
        default_profile: 3,
        ..GlobalProfiles::default()
    };
    profiles.profiles[1].actions = vec![load(1, OTHER)];
    profiles.profiles[2].name = "Night".into();
    profiles.profiles[2].actions = vec![load(2, &own), load(3, OTHER), load(4, "")];
    config.play.profiles = profiles;
    config.play.hotkeys = vec![Hotkey {
        reading: String::new(),
        id: "loud".into(),
        name: "Loud".into(),
        keys: String::new(),
        actions: vec![load(1, &own)],
    }];
    f
}

#[test]
fn removing_an_unplugged_octo_deletes_only_what_the_question_named() {
    let mut f = stored();
    let own = octo().serial;
    assert!(refused(&ask(&mut f, &own, None)), "it is connected");
    f.session.disconnected();
    let named = preview(&mut f, &own);
    assert_eq!(named.description, format!("Loop {own}"));
    assert_eq!(named.profiles.len(), 4);
    assert_eq!(named.profiles[1], "Quiet");
    assert_eq!(named.global_profiles, ["Night"]);
    assert_eq!(named.hotkeys, ["Loud"]);
    assert_eq!(named.pumps, [7]);
    let question = named.question();
    for part in ["Loop", "Quiet", "Night", "Loud", "output 7"] {
        assert!(question.contains(part), "{part}: {question}");
    }
    let unnamed = preview(&mut f, "10000-00003");
    assert!(unnamed.is_empty());
    for wrong in [
        ask(&mut f, OTHER, Some(named.review.clone())),
        ask(&mut f, "10000-00003", Some(named.review.clone())),
        ask(&mut f, "../10000", Some(named.review.clone())),
    ] {
        assert!(refused(&wrong), "{wrong:?}");
    }
    let before = f.session.config.clone();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.port.log.clear();
    assert!(refused(&ask(&mut f, &own, Some(named.review.clone()))));
    f.session.disconnected();
    let here = seen_device(coldplate_proto::octo::USB_PRODUCT_ID, &own, "OCTO");
    f.session.set_seen(vec![here]);
    assert!(refused(&ask(&mut f, &own, Some(named.review.clone()))));
    f.session.set_seen(Vec::new());
    assert_eq!(f.session.config.descriptions, before.descriptions);

    f.session
        .config
        .descriptions
        .insert(own.clone(), "New".into());
    assert!(refused(&ask(&mut f, &own, Some(named.review))));
    let review = preview(&mut f, &own).review;
    assert_eq!(ask(&mut f, &own, Some(review)).reply, [Event::Done]);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);

    f.session = Session::new(
        Config::load(&f.config_path).unwrap(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        f.session.hardware.clone(),
        Box::new(FakeDoer {
            done: Rc::clone(&f.done),
        }),
    );
    assert!(preview(&mut f, &own).is_empty());
    let kept = preview(&mut f, OTHER);
    assert_eq!(kept.description, format!("Loop {OTHER}"));
    assert_eq!((kept.profiles.len(), kept.global_profiles.len()), (4, 2));
    let config = &f.session.config;
    assert_eq!(config.pump_marks, before.pump_marks);
    assert_eq!(config.play.hotkeys.len(), 1);
    assert_eq!(
        config.play.profiles.profiles[2].actions,
        [load(3, OTHER), load(4, "")]
    );
}

#[test]
fn an_octo_with_an_unfinished_save_is_not_removed() {
    let mut f = stored();
    let own = octo().serial;
    f.session.disconnected();
    let review = preview(&mut f, &own).review;
    f.session.held_saves.insert(own.clone());
    assert!(refused(&ask(&mut f, &own, None)));
    assert!(refused(&ask(&mut f, &own, Some(review))));
    assert!(f.session.config.descriptions.contains_key(&own));
}

#[test]
fn an_answer_deletes_only_the_very_actions_and_profiles_it_was_asked_about() {
    let mut f = stored();
    let own = octo().serial;
    f.session.disconnected();
    let asked = preview(&mut f, &own).review;
    let night = |f: &mut Fixture, deeds: Vec<Deed>| {
        f.session.config.play.profiles.profiles[2].actions = deeds;
    };
    let before = f.session.config.play.profiles.profiles[2].actions.clone();
    for deeds in [
        vec![load(4, &own), load(3, OTHER), load(4, "")],
        vec![load(2, &own), load(2, &own), load(3, OTHER), load(4, "")],
    ] {
        night(&mut f, deeds);
        assert!(refused(&ask(&mut f, &own, Some(asked.clone()))));
    }
    night(&mut f, before);
    assert_eq!(preview(&mut f, &own).review, asked);
    let store = ProfileStore::new(&f.session.folders.profiles, &own);
    let mut report = store.load(1).unwrap().unwrap();
    report[100] ^= 1;
    store.save(1, &report).unwrap();
    assert!(refused(&ask(&mut f, &own, Some(asked))));
    assert!(f.session.config.descriptions.contains_key(&own));
}

#[test]
fn removing_an_octo_goes_on_with_the_rounds_of_a_rule() {
    let mut f = stored();
    let own = octo().serial;
    f.session.disconnected();
    f.session.runtime.go_on_from(Some(1234));
    let review = preview(&mut f, &own).review;
    assert_eq!(ask(&mut f, &own, Some(review)).reply, [Event::Done]);
    assert_eq!(f.session.runtime.rounds_from(), Some(1234));
}
