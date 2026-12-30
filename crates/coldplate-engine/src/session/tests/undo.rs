use super::asks::{ask, offsets, set};
use super::overrides::status_at;
use super::*;

const NEUTRAL: [Override; OVERRIDE_CHANNELS] = [Override::NONE; OVERRIDE_CHANNELS];

fn hold(f: &mut Fixture, fan: u8, power: i32) -> Asked {
    let held = ask(
        f,
        Ask::Hold {
            fan,
            power,
            stay: false,
        },
    );
    assert!(held.outcome.reply.contains(&Event::Done), "{held:?}");
    held
}

fn trim(f: &mut Fixture, offset: f64) -> Asked {
    ask(f, Ask::Trim { offset })
}

fn undo(f: &mut Fixture, change: &Asked) -> bool {
    let id = change.undo.expect("the change can be undone");
    let undone = ask(f, Ask::Undo { id });
    assert_eq!(undone.undo, None);
    undone.outcome.reply.contains(&Event::Done)
}

fn back(f: &Fixture, fan: usize) -> Option<i32> {
    f.session.held_back()[fan - 1]
}

fn get(f: &Fixture, setting: &str) -> i32 {
    f.port.settings.get(setting.parse().unwrap())
}

fn given(f: &Fixture, fan: usize) -> i32 {
    let status = f.session.reading.0.as_ref();
    let now = f
        .session
        .overrides_now(status, &|id| f.session.read_last(id))[fan - 1];
    let raised = get(f, &format!("fan{fan}.power"))
        + i32::from(now.input_offset)
        + i32::from(now.output_offset);
    raised * i32::from(now.output_scale) / 1000
}

fn told(asked: &Asked) -> Option<Option<i32>> {
    let backs = asked.outcome.broadcast.iter().rev();
    backs
        .filter_map(|event| match event {
            Event::Overrides { back, .. } => Some(back[7]),
            _ => None,
        })
        .next()
}

#[test]
fn a_held_fan_remembers_the_first_controller_it_came_from() {
    let mut f = fixture();
    set(&mut f, 8, "mode", 2);
    let held = hold(&mut f, 8, 5000);
    assert_eq!((back(&f, 8), told(&held)), (Some(2), Some(Some(2))));
    hold(&mut f, 8, 6000);
    assert_eq!(back(&f, 8), Some(2));
    let returned = set(&mut f, 8, "mode", 2);
    assert_eq!((back(&f, 8), told(&returned)), (None, Some(None)));
    set(&mut f, 8, "mode", 0);
    hold(&mut f, 8, 5000);
    assert_eq!(back(&f, 8), None);
}

#[test]
fn a_fan_put_on_its_preset_for_good_offers_no_way_back_but_undo() {
    let mut f = fixture();
    set(&mut f, 8, "mode", 2);
    let page = r#"{"do":"hold","fan":8,"power":5000,"stay":true}"#;
    let stays = ask(&mut f, serde_json::from_str(page).unwrap());
    assert_eq!((back(&f, 8), get(&f, "fan8.mode")), (None, 0));
    assert!(undo(&mut f, &stays));
    assert_eq!((back(&f, 8), get(&f, "fan8.mode")), (None, 2));
}

#[test]
fn a_held_fan_forgets_its_controller_with_the_window_a_profile_and_a_connection() {
    let mut f = fixture();
    let follows_fan_1 = |f: &mut Fixture| {
        set(f, 8, "mode", 3);
        hold(f, 8, 5000);
        assert_eq!(back(f, 8), Some(3));
    };
    follows_fan_1(&mut f);
    confirmed_set(&mut f, "fan8.mode", 1);
    assert_eq!(back(&f, 8), None);

    follows_fan_1(&mut f);
    switch_to(&mut f, 2);
    assert_eq!((get(&f, "fan8.mode"), back(&f, 8)), (0, None));

    follows_fan_1(&mut f);
    connect_again(&mut f);
    assert_eq!((get(&f, "fan8.mode"), back(&f, 8)), (0, None));
}

#[test]
fn a_fan_held_during_quieter_keeps_its_power_until_quieter_ends() {
    let mut f = fixture();
    for fan in [1, 2] {
        hold(&mut f, fan, 6000);
    }
    trim(&mut f, -20.0);
    hold(&mut f, 1, 5000);
    assert_eq!((given(&f, 1), given(&f, 2)), (5000, 4000));
    trim(&mut f, -30.0);
    assert_eq!((given(&f, 1), given(&f, 2)), (5000, 3000));
    connect_again(&mut f);
    assert_eq!(given(&f, 1), 5000);
    trim(&mut f, 0.0);
    trim(&mut f, 10.0);
    assert_eq!((given(&f, 1), given(&f, 2)), (6000, 7000));
}

#[test]
fn a_held_fan_takes_part_in_quieter_again_after_its_mode_or_the_profile_changed() {
    let mut f = fixture();
    trim(&mut f, -10.0);
    hold(&mut f, 1, 5000);
    set(&mut f, 1, "mode", 2);
    set(&mut f, 1, "mode", 0);
    assert_eq!(given(&f, 1), 4000);
    hold(&mut f, 1, 5000);
    assert_eq!(given(&f, 1), 5000);
    handle(&mut f, Request::SaveProfile { profile: 2 });
    switch_to(&mut f, 2);
    assert_eq!(given(&f, 1), 4000);
}

#[test]
fn a_fan_held_right_after_its_offsets_moved_runs_at_the_power_asked_for() {
    let mut f = fixture();
    set(&mut f, 1, "mode", 2);
    sample_report(&mut f, 1, &status_at(5000, &NEUTRAL));
    let own = Ask::Override {
        fan: 1,
        input_offset: 0.0,
        output_offset: 10.0,
        output_scale: 0.8,
    };
    ask(&mut f, own);
    trim(&mut f, 20.0);
    hold(&mut f, 1, 4000);
    assert_eq!(given(&f, 1), 4000);
    trim(&mut f, 0.0);
    hold(&mut f, 1, 3000);
    assert_eq!(given(&f, 1), 3000);
}

#[test]
fn a_held_fan_with_a_linked_offset_runs_at_the_power_asked_for() {
    let mut f = fixture();
    handle(
        &mut f,
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![boost()],
        },
    );
    link_fan1_to_boost(&mut f);
    sample_report(&mut f, 1, &status_at(5000, &NEUTRAL));
    trim(&mut f, -20.0);
    hold(&mut f, 1, 4000);
    assert_eq!((get(&f, "fan1.power"), given(&f, 1)), (3000, 4000));
    let (id, value) = ("boost".into(), 25.0);
    ask(&mut f, Ask::Input { id, value });
    hold(&mut f, 1, 4000);
    assert_eq!((get(&f, "fan1.power"), given(&f, 1)), (1500, 4000));
}

#[test]
fn undo_brings_back_what_a_held_fan_remembered() {
    let mut f = fixture();
    set(&mut f, 1, "mode", 2);
    trim(&mut f, -10.0);
    let first = hold(&mut f, 1, 5000);
    let ended = trim(&mut f, 0.0);
    let returned = set(&mut f, 1, "mode", 2);
    assert_eq!(back(&f, 1), None);
    assert!(undo(&mut f, &returned));
    assert_eq!(back(&f, 1), Some(2));
    assert!(undo(&mut f, &ended));
    assert_eq!((offsets(&f)[0], given(&f, 1)), (0, 5000));
    assert!(undo(&mut f, &first));
    assert_eq!((get(&f, "fan1.mode"), back(&f, 1)), (2, None));
    set(&mut f, 1, "mode", 0);
    set(&mut f, 1, "power", 5000);
    assert_eq!(offsets(&f)[0], -10);
}

#[test]
fn the_last_twenty_changes_can_be_undone_in_turn() {
    let mut f = fixture();
    let made: Vec<Asked> = (1..=22)
        .map(|step| set(&mut f, 8, "power", 100 * step))
        .collect();
    for (step, change) in made.iter().enumerate().rev() {
        let undone = undo(&mut f, change);
        assert_eq!(undone, step >= 2, "{step}");
    }
    assert_eq!(fan8_power(&f.port), 200);
}

#[test]
fn an_undo_the_window_made_impossible_leaves_the_change_before_it() {
    let mut f = fixture();
    let earlier = set(&mut f, 1, "power", 4000);
    let later = set(&mut f, 8, "power", 5000);
    confirmed_set(&mut f, "fan8.power", 7000);
    assert!(!undo(&mut f, &later));
    assert!(undo(&mut f, &earlier));
    assert_eq!((get(&f, "fan1.power"), fan8_power(&f.port)), (0, 7000));
}

#[test]
fn switching_the_page_off_leaves_nothing_to_undo() {
    let mut f = fixture();
    f.session.config.service.web.on = true;
    hold(&mut f, 1, 5000);
    let quieter = trim(&mut f, -20.0);
    hold(&mut f, 1, 4000);
    for on in [false, true] {
        let mut settings = f.session.config.service.clone();
        settings.web.on = on;
        handle(&mut f, Request::SetService { settings });
    }
    assert!(!undo(&mut f, &quieter));
    assert_eq!(given(&f, 1), 4000);
    trim(&mut f, 10.0);
    assert_eq!(given(&f, 1), 5000);
}

#[test]
fn a_new_profile_name_can_be_undone() {
    let mut f = fixture();
    let name = |f: &mut Fixture, name: &str| {
        let name = name.into();
        ask(f, Ask::RenameProfile { profile: 2, name })
    };
    let own = |f: &Fixture| f.session.device.as_ref().unwrap().profiles.name(2);
    let first = name(&mut f, "Night");
    let second = name(&mut f, "Winter");
    assert!(undo(&mut f, &second));
    assert_eq!(own(&f), "Night");
    assert!(undo(&mut f, &first));
    assert_eq!(own(&f), "");
}

fn switch(profile: u8) -> Ask {
    Ask::SwitchProfile {
        profile,
        alarm_now: false,
    }
}

fn two_profiles(f: &mut Fixture) {
    handle(f, Request::SaveProfile { profile: 1 });
    switch_to(f, 2);
    set(f, 8, "power", 7000);
    handle(f, Request::SaveProfile { profile: 2 });
    switch_to(f, 1);
}

#[test]
fn a_profile_switch_can_be_undone_while_the_settings_are_as_it_left_them() {
    let mut f = fixture();
    two_profiles(&mut f);
    let place = |f: &Fixture| (get(f, "profile"), fan8_power(&f.port));
    hold(&mut f, 8, 3000);
    let earlier = set(&mut f, 1, "power", 4000);
    ask(&mut f, Ask::SaveProfile { profile: 1 });
    let there = ask(&mut f, switch(2));
    assert_eq!(place(&f), (2, 7000));
    assert!(undo(&mut f, &there));
    assert_eq!(place(&f), (1, 3000));
    assert!(undo(&mut f, &earlier));

    ask(&mut f, Ask::SaveProfile { profile: 1 });
    let there = ask(&mut f, switch(2));
    confirmed_set(&mut f, "fan8.power", 8000);
    assert!(!undo(&mut f, &there));
    assert_eq!(place(&f), (2, 8000));
    assert_eq!(ask(&mut f, switch(2)).undo, None);
}

#[test]
fn leaving_unsaved_settings_for_another_profile_offers_no_undo() {
    let mut f = fixture();
    two_profiles(&mut f);
    let mut unsaved = f.port.settings.clone();
    unsaved
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 1234)
        .unwrap();
    f.port.settings = unsaved;
    connect_again(&mut f);
    assert_eq!(ask(&mut f, switch(2)).undo, None);
}

#[test]
fn a_profile_switch_that_only_asked_a_question_is_no_change_to_undo() {
    let mut f = fixture();
    handle(&mut f, Request::SaveProfile { profile: 1 });
    confirmed_set(&mut f, "alarm.signal-output", 1);
    confirmed_set(&mut f, "alarm.sensor2", 1);
    handle(&mut f, Request::SaveProfile { profile: 2 });
    confirmed_set(&mut f, "alarm.sensor2", 0);
    let mut report = status_report();
    report[0x3F..0x41].copy_from_slice(&0x7FFFu16.to_be_bytes());
    sample_report(&mut f, 1, &report);
    let asked = ask(&mut f, switch(2));
    assert_eq!((asked.switches, asked.undo), (Some(2), None));
}

#[test]
fn a_global_profile_switch_can_be_undone_when_the_one_before_loads_the_same_settings() {
    let mut f = fixture();
    two_profiles(&mut f);
    let global = |f: &mut Fixture, profile| ask(f, Ask::SwitchGlobal { profile });
    let profiles = &mut f.session.config.play.profiles.profiles;
    profiles[0].actions = vec![device_profile(1)];
    profiles[1].actions = vec![device_profile(2)];
    let place = |f: &Fixture| (f.session.active_profile, get(f, "profile"));
    global(&mut f, 1);
    for (time, seconds) in [(1, 0), (2, 1), (3, 2)] {
        let checksum = f.port.settings.checksum();
        sample_report(
            &mut f,
            time,
            &later(&before_restart(), seconds, Some(checksum)),
        );
    }
    let there = global(&mut f, 2);
    let settle = |f: &mut Fixture, time: u64| {
        let checksum = f.port.settings.checksum();
        let report = later(&before_restart(), time as u32, Some(checksum));
        sample_report(f, time, &report);
    };
    settle(&mut f, 4);
    assert_eq!(place(&f), (2, 2));
    assert!(undo(&mut f, &there));
    settle(&mut f, 5);
    assert_eq!(place(&f), (1, 1));

    let without = global(&mut f, 3);
    assert_eq!(place(&f), (3, 1));
    assert!(undo(&mut f, &without));
    assert_eq!(place(&f), (1, 1));

    global(&mut f, 3);
    assert_eq!(global(&mut f, 2).undo, None);
    settle(&mut f, 6);
    switch_to(&mut f, 1);
    assert_eq!(global(&mut f, 1).undo, None);
}

#[test]
fn neither_global_profile_loading_settings_can_be_undone_too() {
    let mut f = fixture();
    handle(&mut f, Request::SaveProfile { profile: 1 });
    for profile in [1, 2] {
        let there = ask(&mut f, Ask::SwitchGlobal { profile });
        assert_eq!(there.undo.is_some(), profile == 2);
        if profile == 2 {
            assert!(undo(&mut f, &there));
            assert_eq!(f.session.active_profile, 1);
        }
    }
    let [input, control] = ["boost", "up"].map(String::from);
    f.session.config.play.profiles.profiles[1].actions = vec![Deed::Press { input, control }];
    assert_eq!(ask(&mut f, Ask::SwitchGlobal { profile: 2 }).undo, None);
    assert_eq!(f.session.active_profile, 2);
}

#[test]
fn the_web_page_refuses_fans_that_would_follow_each_other_in_a_loop() {
    let mut f = fixture();
    assert!(set(&mut f, 1, "mode", 3 + 1).undo.is_some());
    assert!(set(&mut f, 2, "mode", 3 + 2).undo.is_some());
    let writes = f.port.writes.len();
    let refused = set(&mut f, 3, "mode", 3);
    assert_eq!(
        refused.outcome.reply,
        [Event::Failed {
            message: coldplate_ipc::i18n::tr("Fans cannot follow each other in a loop."),
        }]
    );
    assert_eq!(f.port.writes.len(), writes);
    assert!(set(&mut f, 3, "mode", 3 + 3).undo.is_some());
}

#[test]
fn quieter_lets_go_of_a_fan_that_reads_no_demand_and_looks_again() {
    let mut f = fixture();
    set(&mut f, 1, "mode", 2);
    set(&mut f, 1, "maximum-power", 10_000);
    trim(&mut f, -20.0);
    let mut time = 0;
    let mut sent = |f: &mut Fixture, demand: u16, held: i16| {
        time += 1;
        let mut overrides = NEUTRAL;
        overrides[0].output_offset = held;
        sample_report(f, time, &status_at(demand, &overrides));
        f.session
            .overrides_unseen
            .map_or(held, |sent| sent[0].output_offset)
    };
    assert_eq!(sent(&mut f, 5000, 0), -2000);
    assert_eq!(sent(&mut f, 0, -2000), 0);
    assert_eq!(sent(&mut f, 1500, 0), -300);
    let before = f.port.overrides.len();
    for demand in [1160, 1240, 1180, 1200] {
        assert_eq!(sent(&mut f, demand, -300), -300);
    }
    assert_eq!(f.port.overrides.len(), before);
    assert_eq!(sent(&mut f, 0, 0), 0);
}

fn plug_in(f: &mut Fixture, serial: &str) {
    f.session.disconnected();
    let info = DeviceInfo {
        serial: serial.into(),
        ..octo()
    };
    f.session.connected(&mut f.port, info).unwrap();
}

#[test]
fn a_held_fan_keeps_its_power_when_another_octo_was_used_in_between() {
    let mut f = fixture();
    trim(&mut f, -20.0);
    hold(&mut f, 1, 5000);
    let first = f.port.settings.clone();
    plug_in(&mut f, "54321-00001");
    switch_to(&mut f, 2);
    set(&mut f, 1, "mode", 2);
    assert_eq!(f.session.held_apart(), [false; Fan::COUNT]);
    f.port.settings = first;
    plug_in(&mut f, "12345-00042");
    assert_eq!(given(&f, 1), 5000);

    plug_in(&mut f, "54321-00001");
    trim(&mut f, -10.0);
    assert_eq!(given(&f, 1), 4000);
}

#[test]
fn a_profile_switch_whose_former_profile_was_saved_over_offers_no_way_back() {
    let mut f = fixture();
    two_profiles(&mut f);
    hold(&mut f, 8, 3000);
    ask(&mut f, Ask::SaveProfile { profile: 1 });
    let there = ask(&mut f, switch(2));
    ask(&mut f, Ask::SaveProfile { profile: 1 });
    assert!(!undo(&mut f, &there));
    assert_eq!((get(&f, "profile"), fan8_power(&f.port)), (2, 7000));
}

#[test]
fn a_global_switch_offers_no_way_back_once_the_profiles_were_changed() {
    let changes: [fn(&mut Fixture); 3] = [
        |f| {
            handle(f, Request::RemoveGlobalProfile { profile: 5 });
        },
        |f| {
            let mut profiles = f.session.config.play.profiles.clone();
            profiles.profiles[5].actions = vec![device_profile(3)];
            handle(f, Request::SetGlobalProfiles { profiles });
        },
        |f| {
            handle(f, Request::SaveProfile { profile: 1 });
        },
    ];
    for change in changes {
        let mut f = fixture();
        two_profiles(&mut f);
        let mut profiles = f.session.config.play.profiles.clone();
        let one = profiles.profiles[0].clone();
        profiles.profiles.resize(7, one);
        for loads_the_first in &mut profiles.profiles[5..] {
            loads_the_first.actions = vec![device_profile(1)];
        }
        handle(&mut f, Request::SetGlobalProfiles { profiles });
        ask(&mut f, Ask::SwitchGlobal { profile: 6 });
        let there = ask(&mut f, Ask::SwitchGlobal { profile: 2 });
        switch_to(&mut f, 2);
        change(&mut f);
        assert!(!undo(&mut f, &there));
        assert_eq!(f.session.active_profile, 2);
    }
}

#[test]
fn an_undo_that_would_close_a_loop_of_followers_is_refused() {
    let mut f = fixture();
    let earlier = set(&mut f, 8, "power", 4000);
    set(&mut f, 1, "mode", 3 + 1);
    let held = hold(&mut f, 1, 5000);
    confirmed_set(&mut f, "fan2.mode", 3);
    assert!(!undo(&mut f, &held));
    assert_eq!((get(&f, "fan1.mode"), get(&f, "fan2.mode")), (0, 3));
    assert_eq!(f.session.web.undo.len(), 2);
    assert_eq!(earlier.undo, Some(1));
}

#[test]
fn undoing_a_common_offset_leaves_a_fan_alone_the_window_put_on_manual() {
    let mut f = fixture();
    set(&mut f, 1, "mode", 2);
    trim(&mut f, -10.0);
    hold(&mut f, 1, 5000);
    let ended = trim(&mut f, 0.0);
    for mode in [1, 0] {
        confirmed_set(&mut f, "fan1.mode", mode);
    }
    assert!(undo(&mut f, &ended));
    assert_eq!((back(&f, 1), given(&f, 1)), (None, 4000));
}
