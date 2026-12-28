use std::cell::RefCell;
use std::rc::Rc;

use coldplate_views::{
    App, AppWindow, BlockRow, Choice, D5Display, D5Setup, DeviceView, FanConfig, FanLive, ItemRow,
    MeterChart, Numbers, Octo, OtherDevice, Page, Play, Press, PropRow, TypedNumber,
};
use i_slint_backend_testing::{ElementHandle, init_no_event_loop};
use slint::platform::{PointerEventButton, WindowEvent, update_timers_and_animations};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, ModelRc, SharedString, VecModel,
};

fn at(app: &AppWindow, label: &str) -> LogicalPosition {
    let field = ElementHandle::find_by_accessible_label(app, label)
        .last()
        .unwrap_or_else(|| panic!("no {label}"));
    let (corner, size) = (field.absolute_position(), field.size());
    LogicalPosition::new(corner.x + size.width / 3.0, corner.y + size.height / 2.0)
}

fn click(app: &AppWindow, position: LogicalPosition) {
    let button = PointerEventButton::Left;
    let window = app.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    let press = app.global::<Press>();
    let asked = || !app.global::<Octo>().get_alarm_question().is_empty();
    let asked_before = asked();
    press.invoke_at(position.x, position.y);
    update_timers_and_animations();
    press.set_asking(asked() && !asked_before);
    if press.get_asking() && !press.get_held() {
        window.dispatch_event(WindowEvent::PointerExited);
    }
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
}

fn type_in(app: &AppWindow, text: &str) {
    for key in text.chars() {
        let text: slint::SharedString = key.into();
        for event in [
            WindowEvent::KeyPressed { text: text.clone() },
            WindowEvent::KeyReleased { text },
        ] {
            app.window().dispatch_event(event);
        }
    }
}

fn open() -> AppWindow {
    init_no_event_loop();
    let app = AppWindow::new().expect("the window");
    app.window().set_size(LogicalSize::new(1600.0, 1000.0));
    app.global::<Numbers>()
        .on_typed(|text, _, _, _, _, _| TypedNumber {
            taken: true,
            raw: text.parse().expect("a whole number"),
        });
    app
}

fn show(app: &AppWindow, page: Page) {
    app.set_page(page);
    app.show().expect("the window opens");
    app.window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
}

fn number() -> PropRow {
    PropRow {
        key: "number".into(),
        label: "Number".into(),
        kind: 1,
        scale: 1,
        maximum: 65_535,
        ..PropRow::default()
    }
}

#[test]
fn a_typed_value_counts_before_the_click_that_follows_it() {
    let app = open();
    let play = app.global::<Play>();
    let text = PropRow {
        key: "text".into(),
        label: "Text".into(),
        kind: 2,
        ..PropRow::default()
    };
    let switch = PropRow {
        key: "switch".into(),
        label: "Switch".into(),
        kind: 3,
        ..PropRow::default()
    };
    let settings = Rc::new(VecModel::from(vec![number(), text, switch]));
    play.set_account_settings(ModelRc::from(Rc::clone(&settings)));
    let heard = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&heard);
    play.on_set_account_setting(move |key, value| {
        seen.borrow_mut().push((key.to_string(), value.to_string()));
    });
    show(&app, Page::Accounts);

    for (field, key, typed) in [("Number", "number", "42"), ("Text", "text", "broker")] {
        let (inside, switch) = (at(&app, field), at(&app, "Switch"));
        click(&app, inside);
        type_in(&app, typed);
        click(&app, inside);
        assert_eq!(
            *heard.borrow(),
            [],
            "{field}: a click inside ends the typing"
        );
        for expected in [vec![(key, typed), ("switch", "1")], vec![("switch", "1")]] {
            click(&app, switch);
            let expected: Vec<_> = expected
                .into_iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect();
            assert_eq!(
                heard.borrow_mut().drain(..).collect::<Vec<_>>(),
                expected,
                "{field}"
            );
        }
    }
    let (inside, switch) = (at(&app, "Number"), at(&app, "Switch"));
    click(&app, inside);
    type_in(&app, "43");
    let set_elsewhere = PropRow {
        number: 7,
        ..number()
    };
    settings.set_row_data(0, set_elsewhere);
    click(&app, switch);
    assert_eq!(*heard.borrow(), [("switch".to_string(), "1".to_string())]);
}

#[test]
fn a_typed_value_stays_with_its_block() {
    let app = open();
    let play = app.global::<Play>();
    let block = |id: i32, name: &str| BlockRow {
        id,
        name: name.into(),
        symbol: "In".into(),
        x: 40.0,
        y: 100.0 * id as f32,
        w: 200.0,
        h: 60.0,
        ..BlockRow::default()
    };
    play.set_blocks(ModelRc::from(
        [block(1, "first"), block(2, "second")].as_slice(),
    ));
    play.set_sensors(ModelRc::from([ItemRow::default()].as_slice()));
    play.set_sensors_running(true);
    play.set_block_title("In".into());
    play.set_block_settings(ModelRc::from([number()].as_slice()));
    let heard = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&heard);
    play.on_select_block(move |id| seen.borrow_mut().push(format!("block {id}")));
    let seen = Rc::clone(&heard);
    play.on_set_block_setting(move |_, value| seen.borrow_mut().push(value.to_string()));
    show(&app, Page::VirtualSensors);

    let (field, second) = (at(&app, "Number"), at(&app, "In second"));
    click(&app, field);
    type_in(&app, "42");
    click(&app, second);
    assert_eq!(
        heard.borrow_mut().drain(..).collect::<Vec<_>>(),
        ["42", "block 2"]
    );
}

#[test]
fn a_click_still_counts_when_the_page_moves_or_a_question_opens() {
    let app = open();
    app.window().set_size(LogicalSize::new(1600.0, 2000.0));
    let octo = app.global::<Octo>();
    let fan = FanConfig {
        mode: 2,
        hold_min: true,
        can_stop: true,
        max_power: 10_000,
        fallback: 10_000,
        ..FanConfig::default()
    };
    let fans = Rc::new(VecModel::from(vec![fan]));
    octo.set_connected(true);
    octo.set_fans(ModelRc::from(Rc::clone(&fans)));
    octo.set_fans_live(ModelRc::from([FanLive::default()].as_slice()));
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (seen, weak) = (Rc::clone(&heard), app.as_weak());
    octo.on_set_fan(move |_, key, value| {
        seen.borrow_mut().push((key.to_string(), value));
        let app = weak.unwrap();
        let press = app.global::<Press>();
        let mut fan = fans.row_data(0).expect("the fan");
        if key != "minimum-power" {
            assert!(!press.get_held());
            if press.get_follow() != 0 {
                press.set_second(true);
                app.global::<Octo>().set_alarm_question("Second".into());
            }
            return;
        }
        if fan.pump {
            press.set_second(false);
            app.global::<Octo>().set_alarm_question("Review".into());
        } else {
            (fan.min_power, fan.can_stop, fan.pump) = (value, value == 0, value == 0);
            fans.set_row_data(0, fan);
        }
    });
    let seen = Rc::clone(&heard);
    octo.on_copy_fan_to_profiles(move |_| seen.borrow_mut().push(("copy".into(), 0)));
    let (seen, weak) = (Rc::clone(&heard), app.as_weak());
    octo.on_confirm_alarm_change(move || {
        seen.borrow_mut().push(("yes".into(), 0));
        let app = weak.unwrap();
        app.global::<Octo>().set_alarm_question("".into());
        let press = app.global::<Press>();
        press.set_follow(press.get_waiting());
        press.set_waiting(0);
    });
    let weak = app.as_weak();
    octo.on_cancel_alarm_change(move || {
        let app = weak.unwrap();
        app.global::<Octo>().set_alarm_question("".into());
    });
    show(&app, Page::Fans);
    let hold = "Never go below the minimum";
    let copy = "Copy to the Other Device Profiles\u{2026}";
    let (yes, no, round) = ("\t ", "\u{1b}", "\t\t\t\u{19}\n");
    for (typed, label, keys, last, expected) in [
        ("2000", hold, "", "", "hold-minimum-power"),
        ("0", hold, "", "", "hold-minimum-power"),
        ("3000", "Power preset", no, "", ""),
        ("3100", hold, yes, round, "yes hold-minimum-power yes"),
        ("3200", copy, yes, "", "yes copy"),
        ("3300", "Power preset", yes, no, "yes mode"),
    ] {
        let field = ElementHandle::find_by_accessible_label(&app, "Minimum power in %")
            .nth(1)
            .expect("the field")
            .absolute_position();
        let field = LogicalPosition::new(field.x + 15.0, field.y + 10.0);
        let target = at(&app, label);
        click(&app, field);
        app.window().dispatch_event(WindowEvent::KeyPressed {
            text: slint::platform::Key::End.into(),
        });
        for _ in 0..5 {
            type_in(&app, "\u{8}");
        }
        type_in(&app, typed);
        click(&app, target);
        type_in(&app, keys);
        update_timers_and_animations();
        if !last.is_empty() {
            assert_eq!(octo.get_alarm_question(), "Second");
            type_in(&app, last);
        }
        assert_eq!(octo.get_alarm_question(), "");
        let heard: Vec<_> = heard.borrow_mut().drain(..).collect();
        assert_eq!(heard[0], ("minimum-power".into(), typed.parse().unwrap()));
        let names: Vec<_> = heard[1..].iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names.join(" "), expected);
    }
}

#[test]
fn nothing_behind_an_open_question_can_be_reached() {
    let app = open();
    let (octo, choice) = (app.global::<Octo>(), app.global::<Choice>());
    let heard = Rc::new(RefCell::new(String::new()));
    let hear = |name| {
        let heard = Rc::clone(&heard);
        move || heard.borrow_mut().push(name)
    };
    octo.on_cancel_alarm_change(hear('n'));
    octo.on_confirm_alarm_change(hear('y'));
    choice.on_use_this(hear('t'));
    choice.on_use_other(hear('o'));
    choice.on_remove_logins(hear('l'));
    show(&app, Page::Overview);
    octo.set_alarm_question("Review".into());
    update_timers_and_animations();
    click(&app, at(&app, "Quick View"));
    type_in(&app, &"\t ".repeat(5));
    type_in(&app, &"\u{19} ".repeat(4));
    assert_eq!(heard.take(), "ynynynyny");
    assert_eq!(app.get_page(), Page::Overview);
    octo.set_alarm_question("".into());
    choice.set_asking(true);
    choice.set_this_button("This".into());
    choice.set_logins_button("Logins".into());
    choice.set_shown(true);
    update_timers_and_animations();
    click(&app, at(&app, "Quick View"));
    type_in(&app, &"\t ".repeat(4));
    type_in(&app, &"\u{19} ".repeat(4));
    assert_eq!(heard.take(), "ototolol");
    assert_eq!(app.get_page(), Page::Overview);
    choice.set_shown(false);
    update_timers_and_animations();
    click(&app, at(&app, "Quick View"));
    assert_eq!(app.get_page(), Page::QuickView);
}

fn pump_display(set: &[(String, String)]) -> D5Display {
    let value = |key: &str| {
        let last = set.iter().rev().find(|(name, _)| name == key);
        last.map_or(0, |(_, value)| value.parse().expect("a whole number"))
    };
    let row = |key: &str, kind| PropRow {
        key: key.into(),
        label: key.into(),
        kind,
        on: value(key) != 0,
        choice: value(key),
        choices: ["Low", "High"].map(SharedString::from).into(),
        ..PropRow::default()
    };
    D5Display {
        brightness: [row("brightness", 8)].into(),
        page_time: PropRow {
            number: value("page-time"),
            maximum: 60,
            ..row("page-time", 1)
        },
        cycle: row("cycle", 3),
        switches: [row("rotate", 3), row("keys", 3)].into(),
        units: [row("flow-unit", 8)].into(),
        pages: [row("page1", 3), row("page2", 3)].into(),
        charts: [MeterChart {
            page: row("page12", 3),
            source: row("source", 8),
            interval: row("interval", 8),
        }]
        .into(),
        ..D5Display::default()
    }
}

#[test]
fn the_first_click_after_a_page_time_counts_on_the_pump_display() {
    let app = open();
    app.window().set_size(LogicalSize::new(1600.0, 2000.0));
    let device = app.global::<App>();
    device.set_other_devices(
        [OtherDevice {
            d5next: true,
            ..OtherDevice::default()
        }]
        .into(),
    );
    device.set_other_view(DeviceView::Display);
    device.set_service_connected(true);
    device.set_can_edit_d5_pages(true);
    device.set_d5_setup(D5Setup {
        firmware: 1,
        display: pump_display(&[]),
        ..D5Setup::default()
    });
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (seen, weak) = (Rc::clone(&heard), app.as_weak());
    device.on_edit_d5_page(move |key, value| {
        seen.borrow_mut().push((key.to_string(), value.to_string()));
        let app = weak.unwrap();
        let device = app.global::<App>();
        let mut setup = device.get_d5_setup();
        setup.display = pump_display(&seen.borrow()).fill_rows_of(&setup.display);
        device.set_d5_setup(setup);
    });
    show(&app, Page::OtherDevice);
    let next = "\u{f701}\n";
    let mut expected: Vec<(String, String)> = Vec::new();
    for (typed, label, keys, value) in [
        ("25", "brightness", next, "1"),
        ("5", "rotate", "", "1"),
        ("6", "keys", "", "1"),
        ("7", "page2", "", "1"),
        ("8", "rotate", "", "0"),
        ("9", "brightness", "\u{f700}\n", "0"),
        ("10", "flow-unit", next, "1"),
        ("11", "source", next, "1"),
        ("12", "interval", next, "1"),
    ] {
        click(&app, at(&app, "page-time"));
        type_in(&app, &"\u{8}".repeat(3));
        type_in(&app, typed);
        click(&app, at(&app, label));
        type_in(&app, keys);
        update_timers_and_animations();
        for (key, value) in [("page-time", typed), (label, value)] {
            expected.push((key.into(), value.into()));
        }
        assert_eq!(*heard.borrow(), expected);
    }
}
