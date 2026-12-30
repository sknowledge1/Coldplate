use super::*;

fn watching(program: &str, title: &str) -> Graph {
    let kind = Kind::Process {
        name: program.into(),
    };
    let mut block = Block::new(2, kind, 0.0, 0.0);
    block.name = title.into();
    graph_of(vec![block])
}

fn sensor(id: &str, graph: Graph) -> VirtualSensor {
    VirtualSensor {
        id: id.into(),
        name: "Runs".into(),
        active: true,
        unit: Unit::Number,
        keep: false,
        graph,
    }
}

fn note(name: &str, sources: &[&str], graph: Graph) -> OutputAction {
    OutputAction {
        action: Action::Log {
            text: "Look".into(),
            data: sources.iter().map(|id| (*id).to_string()).collect(),
        },
        ..shutting_down(name, graph)
    }
}

/// Sends the list as 0.11.1 does: without a protocol. Says whether it was taken.
fn sent_by_an_older_window(f: &mut Fixture, request: &Request) -> bool {
    let mut line = serde_json::to_value(request).unwrap();
    line.as_object_mut().unwrap().remove("protocol").unwrap();
    let files = [
        f.config_path.clone(),
        f.config_path.with_file_name("automation.json"),
    ];
    let read = || files.clone().map(|path| std::fs::read(path).ok());
    let (saved, play) = (read(), f.session.config.play.clone());
    let reply = handle(f, serde_json::from_value(line).unwrap()).reply;
    if reply == [Event::Done] {
        return true;
    }
    assert!(
        matches!(&reply[..], [Event::Failed { message }] if message.contains("older")),
        "{reply:?}"
    );
    assert_eq!(read(), saved);
    assert_eq!(f.session.config.play, play);
    false
}

#[test]
fn an_older_window_cannot_clear_the_program_of_a_sensor_it_does_not_know() {
    let mut f = fixture();
    let set =
        |sensors: Vec<VirtualSensor>, protocol| Request::SetVirtualSensors { sensors, protocol };
    let [blank, extra] = ["runs", "extra"].map(|id| sensor(id, watching("", "")));
    for (program, title) in [("firefox", "Browser"), ("firefox", ""), ("", "Browser")] {
        let runs = sensor("runs", watching(program, title));
        let stored = vec![runs, extra.clone()];
        assert_eq!(handle(&mut f, set(stored, PROTOCOL)).reply[0], Event::Done);
        let mut added = vec![blank.clone(), extra.clone()];
        added.push(sensor("new", Graph::empty()));
        assert!(!sent_by_an_older_window(&mut f, &set(added, 0)));
        let kept = vec![blank.clone()];
        assert!(!sent_by_an_older_window(&mut f, &set(kept, 0)));
        let deleted = vec![extra.clone()];
        assert!(sent_by_an_older_window(&mut f, &set(deleted, 0)));
    }
}

#[test]
fn an_older_window_cannot_clear_what_it_does_not_know_of_an_action() {
    let set = |actions: Vec<OutputAction>, protocol| Request::SetActions { actions, protocol };
    let plain = |name| note(name, &[], watching("", ""));
    let sources = note("Tell", &["octo/sensor1"], watching("", ""));
    let program = note("Tell", &[], watching("firefox", "Browser"));
    for kept in [sources, program] {
        let mut f = fixture();
        let stored = vec![plain("First"), kept, plain("Last")];
        assert_eq!(handle(&mut f, set(stored, PROTOCOL)).reply[0], Event::Done);
        let seen = [plain("First"), plain("Tell"), plain("Last")];
        let refused = [
            [&seen[..], &[plain("New")]].concat(),
            vec![plain("First"), plain("Renamed"), plain("Last")],
            vec![plain("Tell"), plain("Last")],
        ];
        for actions in refused {
            assert!(!sent_by_an_older_window(&mut f, &set(actions, 0)));
        }
        let deleted = vec![plain("First"), plain("Last")];
        assert!(sent_by_an_older_window(&mut f, &set(deleted, 0)));
    }
}

#[test]
fn an_older_window_cannot_clear_the_sources_by_choosing_another_kind_of_alert() {
    let mut f = fixture();
    let set = |actions, protocol| Request::SetActions { actions, protocol };
    let stored = vec![note("Tell", &["octo/sensor1"], Graph::empty())];
    assert_eq!(handle(&mut f, set(stored, PROTOCOL)).reply, [Event::Done]);
    let with = |action| {
        vec![OutputAction {
            action,
            ..note("Tell", &[], Graph::empty())
        }]
    };
    let journal = Action::Journal {
        text: "Look".into(),
        data: Vec::new(),
    };
    assert!(!sent_by_an_older_window(&mut f, &set(with(journal), 0)));
    assert!(sent_by_an_older_window(&mut f, &set(with(Action::None), 0)));
}

#[test]
fn an_older_window_that_deletes_one_of_two_alike_actions_clears_nothing_of_the_other() {
    let set = |actions, protocol| Request::SetActions { actions, protocol };
    let plain = note("Tell", &[], watching("", ""));
    let sources = note("Tell", &["octo/sensor1"], watching("", ""));
    let program = note("Tell", &[], watching("firefox", "Browser"));
    for stored in [
        vec![plain.clone(), sources.clone()],
        vec![sources.clone(), plain.clone()],
        vec![plain.clone(), program.clone()],
        vec![sources, program],
    ] {
        let mut f = fixture();
        assert_eq!(handle(&mut f, set(stored, PROTOCOL)).reply, [Event::Done]);
        assert!(!sent_by_an_older_window(
            &mut f,
            &set(vec![plain.clone()], 0)
        ));
        assert!(sent_by_an_older_window(&mut f, &set(Vec::new(), 0)));
    }
}

#[test]
fn an_older_window_goes_on_working_where_nothing_is_lost() {
    let mut f = fixture();
    let mail = |name: &str| OutputAction {
        action: Action::Email {
            account: "Post".into(),
            to: "me@example.invalid".into(),
            to_name: String::new(),
            subject: "Hot".into(),
            text: String::new(),
            data: vec!["octo/sensor1".into()],
        },
        ..note(name, &[], watching("", ""))
    };
    for actions in [
        vec![note("Tell", &[], watching("", "")), mail("Mail")],
        vec![note("Renamed", &[], watching("", "")), mail("Mail")],
        vec![mail("Mail"), mail("Mail 2")],
        Vec::new(),
    ] {
        let set = Request::SetActions {
            actions,
            protocol: 0,
        };
        assert!(sent_by_an_older_window(&mut f, &set));
    }
    for sensors in [
        vec![sensor("runs", watching("", ""))],
        vec![
            sensor("runs", watching("", "")),
            sensor("new", Graph::empty()),
        ],
    ] {
        let set = Request::SetVirtualSensors {
            sensors,
            protocol: 0,
        };
        assert!(sent_by_an_older_window(&mut f, &set));
    }
}

#[test]
fn this_window_can_clear_a_program_and_the_sources() {
    let mut f = fixture();
    for (program, sources) in [("firefox", &["octo/sensor1"][..]), ("", &[])] {
        let sensors = vec![sensor("runs", watching(program, ""))];
        let actions = vec![note("Tell", sources, watching(program, ""))];
        for request in [
            Request::SetVirtualSensors {
                sensors,
                protocol: PROTOCOL,
            },
            Request::SetActions {
                actions,
                protocol: PROTOCOL,
            },
        ] {
            assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        }
    }
}

#[test]
fn an_older_window_cannot_change_a_unit_it_does_not_know_to_a_plain_number() {
    let mut f = fixture();
    let in_unit = |unit| {
        let input = InputValue { unit, ..boost() };
        let sensor = VirtualSensor {
            unit,
            ..sensor("runs", Graph::empty())
        };
        let inputs = vec![input];
        let sensors = vec![sensor];
        [
            Request::SetInputs {
                inputs,
                protocol: PROTOCOL,
            },
            Request::SetVirtualSensors {
                sensors,
                protocol: PROTOCOL,
            },
        ]
    };
    for unit in Unit::ALL {
        for (stored, seen) in in_unit(unit).iter().zip(in_unit(Unit::Rational)) {
            assert_eq!(handle(&mut f, stored.clone()).reply[0], Event::Done);
            let known = unit.newer_name().is_none();
            assert_eq!(sent_by_an_older_window(&mut f, &seen), known, "{unit:?}");
        }
        for chosen in in_unit(Unit::Celsius) {
            assert!(sent_by_an_older_window(&mut f, &chosen));
        }
    }
}

#[test]
fn an_older_window_cannot_clear_the_message_of_an_action_without_a_text_of_its_own() {
    let mut f = fixture();
    let set = |actions, protocol| Request::SetActions { actions, protocol };
    let plain = shutting_down("Stop", Graph::empty());
    let stored = OutputAction {
        message: "It is too hot".into(),
        ..plain.clone()
    };
    let send = set(vec![stored, note("Tell", &[], Graph::empty())], PROTOCOL);
    assert_eq!(handle(&mut f, send).reply, [Event::Done]);
    let renamed = OutputAction {
        name: "Halt".into(),
        ..plain.clone()
    };
    for kept in [plain, renamed] {
        let sent = vec![kept, note("Tell", &[], Graph::empty())];
        assert!(!sent_by_an_older_window(&mut f, &set(sent, 0)));
    }
    for kind in 0..=12 {
        let sent = vec![
            OutputAction {
                action: Action::of_kind(kind),
                ..shutting_down("Stop", Graph::empty())
            },
            note("Tell", &[], Graph::empty()),
        ];
        assert!(!sent_by_an_older_window(&mut f, &set(sent, 0)), "{kind}");
    }
    let without = vec![note("Tell", &[], Graph::empty())];
    assert!(sent_by_an_older_window(&mut f, &set(without, 0)));
}
