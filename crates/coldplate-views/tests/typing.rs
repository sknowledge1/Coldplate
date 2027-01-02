use std::cell::RefCell;
use std::rc::Rc;

use coldplate_views::{
    App, AppWindow, BlockRow, Choice, D5Display, D5Setup, DeviceView, FanConfig, FanLive,
    FlowPoint, FlowSetup, ItemRow, MeterAlarm, MeterChart, Numbers, Octo, OtherDevice, Page,
    PageInfo, Pages, Play, Press, PropRow, TypedNumber,
};
use i_slint_backend_testing::{AccessibleRole, ElementHandle, init_no_event_loop};
use slint::platform::{Key, PointerEventButton, WindowEvent, update_timers_and_animations};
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
fn a_number_field_reused_for_another_scale_keeps_the_saved_value() {
    let app = open();
    let play = app.global::<Play>();
    let hysteresis = PropRow {
        number: 10,
        scale: 100,
        decimals: 2,
        ..number()
    };
    let switch = PropRow {
        key: "switch".into(),
        label: "Switch".into(),
        kind: 3,
        ..PropRow::default()
    };
    let settings = Rc::new(VecModel::from(vec![hysteresis, switch]));
    play.set_account_settings(ModelRc::from(Rc::clone(&settings)));
    let heard = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&heard);
    play.on_set_account_setting(move |key, _| seen.borrow_mut().push(key.to_string()));
    show(&app, Page::Accounts);

    click(&app, at(&app, "Number"));
    let delay = PropRow {
        number: 10,
        ..number()
    };
    settings.set_row_data(0, delay);
    update_timers_and_animations();
    type_in(&app, &char::from(Key::Tab).to_string());
    click(&app, at(&app, "Switch"));
    assert_eq!(*heard.borrow(), ["switch"]);
}

#[test]
fn a_typed_value_counts_before_its_block_is_kept() {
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
    for (kept, asked) in [(true, "kept"), (false, "left")] {
        let seen = Rc::clone(&heard);
        let listen = move || seen.borrow_mut().push(asked.to_string());
        if kept {
            play.on_keep_form(listen);
        } else {
            play.on_leave_form(listen);
        }
    }
    let seen = Rc::clone(&heard);
    play.on_set_block_setting(move |_, value| seen.borrow_mut().push(value.to_string()));
    show(&app, Page::VirtualSensors);

    play.set_form_open(true);
    update_timers_and_animations();
    // Places in the panel count from its own top. It ends with the window, 12 px below the tick.
    let tick = ElementHandle::find_by_accessible_label(&app, "Keep the Changes").last();
    let tick = tick.expect("the tick");
    let top = 1000.0 - (tick.absolute_position().y + tick.size().height + 12.0);

    for (typed, button, asked) in [("42", "Keep the Changes", "kept"), ("43", "Back", "left")] {
        let [field, button] = ["Number", button].map(|label| {
            let place = at(&app, label);
            LogicalPosition::new(place.x, place.y + top)
        });
        click(&app, field);
        type_in(&app, typed);
        click(&app, button);
        assert_eq!(
            heard.borrow_mut().drain(..).collect::<Vec<_>>(),
            [typed, asked]
        );
    }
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

#[test]
fn keys_scroll_a_page_and_leave_its_controls_alone() {
    let app = open();
    let play = app.global::<Play>();
    let rows: Vec<_> = (0..80)
        .map(|row| PropRow {
            key: format!("row {row}").into(),
            label: format!("row {row}").into(),
            number: 500,
            ..number()
        })
        .collect();
    play.set_account_settings(rows.as_slice().into());
    let heard = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&heard);
    play.on_set_account_setting(move |key, value| {
        seen.borrow_mut().push((key.to_string(), value.to_string()));
    });
    show(&app, Page::Accounts);
    let press = |key: Key| {
        type_in(&app, &SharedString::from(key));
        update_timers_and_animations();
    };
    let pitch = at(&app, "row 1").y - at(&app, "row 0").y;
    let row = |number: i32| {
        let found = ElementHandle::find_by_accessible_label(&app, &format!("row {number}")).last();
        found.map(|field| field.absolute_position().y)
    };
    let moved = || {
        let shown = (0..80).find_map(|number| Some((number, row(number)?)));
        let (number, y) = shown.expect("a row in sight");
        (y - pitch * number as f32).round()
    };
    let top = moved();
    let keys_work = |from: &str| {
        press(Key::PageDown);
        let page = top - moved();
        assert!((600.0..1000.0).contains(&page), "{from}: {page}");
        press(Key::DownArrow);
        assert!(moved() < top - page, "{from}");
        press(Key::UpArrow);
        press(Key::PageUp);
        assert_eq!(moved(), top, "{from}");
        press(Key::End);
        let last = row(79);
        assert!(last.is_some(), "{from}");
        press(Key::PageDown);
        assert_eq!(row(79), last, "{from}");
        press(Key::Home);
        assert_eq!(moved(), top, "{from}");
    };
    keys_work("a window just opened");
    let text =
        "Output actions use these accounts. Passwords are saved in a file only you can read.";
    for label in ["Quick View", text] {
        click(&app, at(&app, label));
        app.set_page(Page::Accounts);
        update_timers_and_animations();
        keys_work(label);
    }
    assert_eq!(*heard.borrow(), []);

    click(&app, at(&app, "row 0"));
    for key in [Key::DownArrow, Key::PageDown, Key::UpArrow, Key::PageUp] {
        press(key);
    }
    let edits: Vec<_> = heard.borrow_mut().drain(..).map(|(_, to)| to).collect();
    assert_eq!(edits, ["499", "490", "501", "510"]);
    press(Key::End);
    press(Key::Home);
    assert_eq!((moved(), heard.borrow().len()), (top, 0));
    type_in(&app, &"\t".repeat(60));
    std::thread::sleep(std::time::Duration::from_millis(300));
    update_timers_and_animations();
    let shown = at(&app, "row 60").y;
    assert!((0.0..1000.0).contains(&shown), "{shown}");
    click(&app, at(&app, "row 60"));
    let place = moved();
    press(Key::DownArrow);
    assert_eq!((moved(), heard.borrow_mut().drain(..).len()), (place, 1));

    app.global::<Octo>().set_alarm_question("Review".into());
    update_timers_and_animations();
    click(&app, at(&app, "Review"));
    press(Key::PageDown);
    assert_eq!(moved(), place);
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

type Edits = Rc<RefCell<Vec<(String, String)>>>;

fn meter(view: DeviceView, edits: &[(String, String)]) -> FlowSetup {
    let value = |key: &str| {
        let last = edits.iter().rev().find(|(name, _)| name == key);
        last.map_or(0, |(_, value)| value.parse().expect("a whole number"))
    };
    let row = |key: &str, kind, choices: &[&str]| {
        let choices: Vec<SharedString> = choices.iter().map(|&name| name.into()).collect();
        PropRow {
            key: key.into(),
            label: key.into(),
            kind,
            scale: 1,
            maximum: 1000,
            number: value(key),
            on: value(key) != 0,
            choice: value(key),
            choices: choices.as_slice().into(),
            ..PropRow::default()
        }
    };
    let alarm = |name: &str| MeterAlarm {
        enabled: row(name, 3, &[]),
        limit: row(&format!("{name} limit"), 1, &[]),
        ..MeterAlarm::default()
    };
    let shared = FlowSetup {
        device: "high flow NEXT".into(),
        signal_known: true,
        changes: format!("{edits:?}").into(),
        ..FlowSetup::default()
    };
    if view == DeviceView::Alarms {
        return FlowSetup {
            alarms: [alarm("flow"), alarm("coolant")].into(),
            fields: [
                row("delay", 1, &[]),
                row("buzzer", 3, &[]),
                row("signal", 8, &["Speed", "Flow"]),
            ]
            .into(),
            ..shared
        };
    }
    let point = |number: i32| FlowPoint {
        rate: value(&format!("flow.point{number}.rate")),
        correction: value(&format!("flow.point{number}.correction")),
    };
    FlowSetup {
        fields: [
            row("internal", 1, &[]),
            row("external", 1, &[]),
            row("liquid", 5, &["Ultra", "Water"]),
            row("bore", 5, &["Wide", "Narrow"]),
        ]
        .into(),
        points: [point(1), point(2)].into(),
        ..shared
    }
}

fn open_meter(view: DeviceView) -> (AppWindow, Edits) {
    let app = open();
    app.window().set_size(LogicalSize::new(1600.0, 2000.0));
    let device = app.global::<App>();
    device.set_other_devices(
        [OtherDevice {
            highflow: true,
            ..OtherDevice::default()
        }]
        .into(),
    );
    device.set_other_view(view);
    device.set_service_connected(true);
    device.set_can_calibrate_flow(true);
    device.set_can_edit_flow_alarms(true);
    device.set_flow_setup(meter(view, &[]));
    let edits = Edits::default();
    let (seen, weak) = (Rc::clone(&edits), app.as_weak());
    device.on_edit_flow(move |key, value| {
        seen.borrow_mut().push((key.to_string(), value.to_string()));
        let app = weak.unwrap();
        let device = app.global::<App>();
        let setup = meter(view, &seen.borrow()).fill_rows_of(&device.get_flow_setup());
        device.set_flow_setup(setup);
    });
    show(&app, Page::OtherDevice);
    (app, edits)
}

fn type_over(app: &AppWindow, text: &str) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::End.into(),
    });
    type_in(app, &"\u{8}".repeat(5));
    type_in(app, text);
}

fn check(edits: &Edits, expected: &[(&str, &str)]) {
    update_timers_and_animations();
    let edits: Vec<_> = edits.borrow_mut().drain(..).collect();
    let edits: Vec<_> = edits
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    assert_eq!(edits, expected);
}

#[test]
fn one_click_switches_a_meter_alarm_on_after_its_limit_is_typed() {
    let (app, edits) = open_meter(DeviceView::Alarms);
    click(&app, at(&app, "flow limit"));
    type_over(&app, "40");
    click(&app, at(&app, "flow"));
    let alarms = app.global::<App>().get_flow_setup().alarms;
    let flow = alarms.row_data(0).expect("the flow alarm");
    assert!(flow.enabled.on);
    assert_eq!(flow.limit.number, 40);
    check(&edits, &[("flow limit", "40"), ("flow", "1")]);

    click(&app, at(&app, "flow limit"));
    type_over(&app, "50");
    click(&app, at(&app, "coolant limit"));
    type_over(&app, "60");
    click(&app, at(&app, "buzzer"));
    let expected = [
        ("flow limit", "50"),
        ("coolant limit", "60"),
        ("buzzer", "1"),
    ];
    check(&edits, &expected);

    click(&app, at(&app, "delay"));
    type_over(&app, "7");
    type_in(&app, "\t ");
    check(&edits, &[("delay", "7"), ("buzzer", "1")]);

    click(&app, at(&app, "delay"));
    type_over(&app, "8");
    click(&app, at(&app, "signal"));
    type_in(&app, "\u{f701}\n");
    check(&edits, &[("delay", "8"), ("signal", "1")]);
}

#[test]
fn numbers_typed_one_after_another_all_count_on_the_meter() {
    let (app, edits) = open_meter(DeviceView::Sensors);
    click(&app, at(&app, "internal"));
    type_over(&app, "15");
    click(&app, at(&app, "external"));
    type_over(&app, "20");
    click(&app, at(&app, "Water"));
    let expected = [("internal", "15"), ("external", "20"), ("liquid", "1")];
    check(&edits, &expected);

    click(&app, at(&app, "internal"));
    type_over(&app, "16");
    type_in(&app, "\t");
    type_over(&app, "21");
    click(&app, at(&app, "Narrow"));
    let expected = [("internal", "16"), ("external", "21"), ("bore", "1")];
    check(&edits, &expected);

    click(&app, at(&app, "Flow rate at point 1 (l/h)"));
    type_over(&app, "100");
    type_in(&app, "\t");
    type_over(&app, "25");
    type_in(&app, "\t");
    type_over(&app, "200");
    type_in(&app, "\n");
    let expected = [
        ("flow.point1.rate", "100"),
        ("flow.point1.correction", "25"),
        ("flow.point2.rate", "200"),
    ];
    check(&edits, &expected);
}

#[test]
fn a_page_name_is_finished_by_enter_or_a_click_elsewhere() {
    let app = open();
    let pages = app.global::<Pages>();
    let page = PageInfo {
        name: "Loop".into(),
        unlocked: false,
    };
    pages.set_pages(ModelRc::from([page]));
    pages.set_current(0);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&heard);
    pages.on_rename_page(move |name| seen.borrow_mut().push(name.to_string()));
    let seen = Rc::clone(&heard);
    pages.on_edit_finished(move || seen.borrow_mut().push("finished".to_owned()));
    show(&app, Page::OverviewSettings);

    let field = at(&app, "Page name");
    click(&app, field);
    type_in(&app, "ab");
    assert!(!heard.borrow().iter().any(|entry| entry == "finished"));
    type_in(&app, &SharedString::from(Key::Return));
    let count = || {
        heard
            .borrow()
            .iter()
            .filter(|entry| *entry == "finished")
            .count()
    };
    assert_eq!(count(), 1, "{heard:?}");

    type_in(&app, "c");
    assert_eq!(count(), 1, "{heard:?}");
    click(&app, LogicalPosition::new(900.0, 800.0));
    assert_eq!(count(), 2, "{heard:?}");
    click(&app, field);
    click(&app, LogicalPosition::new(900.0, 800.0));
    assert_eq!(count(), 2, "{heard:?}");
}

/// Where the slider's handle is, for a value from 0 to `most`, and its left end.
fn handle(app: &AppWindow, label: &str, value: i32, most: f32) -> (LogicalPosition, f32, f32) {
    let slider = ElementHandle::find_by_accessible_label(app, label)
        .find(|one| one.accessible_role() == Some(AccessibleRole::Slider))
        .unwrap_or_else(|| panic!("no slider {label}"));
    let (corner, size) = (slider.absolute_position(), slider.size());
    let travel = size.width - 11.0;
    let x = corner.x + 5.5 + travel * value as f32 / most;
    let y = corner.y + size.height / 2.0;
    (LogicalPosition::new(x, y), corner.x, travel)
}

fn pull(app: &AppWindow, from: LogicalPosition, to: LogicalPosition) {
    let button = PointerEventButton::Left;
    let window = app.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: from });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: from,
        button,
    });
    app.global::<Press>().invoke_at(from.x, from.y);
    update_timers_and_animations();
    window.dispatch_event(WindowEvent::PointerMoved { position: to });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: to,
        button,
    });
    update_timers_and_animations();
}

#[test]
fn a_click_beside_the_handle_of_a_power_slider_is_one_small_step_for_a_pump_too() {
    let app = open();
    app.window().set_size(LogicalSize::new(1600.0, 2400.0));
    app.global::<Numbers>()
        .on_typed(|text, scale, _, _, _, _| TypedNumber {
            taken: true,
            raw: text.parse::<i32>().expect("a whole number") * scale,
        });
    let octo = app.global::<Octo>();
    let fan = FanConfig {
        pump: true,
        power: 8000,
        fallback: 8000,
        max_power: 10_000,
        ..FanConfig::default()
    };
    let fans = Rc::new(VecModel::from(vec![fan]));
    octo.set_connected(true);
    octo.set_fans(ModelRc::from(Rc::clone(&fans)));
    octo.set_fans_live(ModelRc::from([FanLive::default()].as_slice()));
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (seen, kept) = (Rc::clone(&heard), Rc::clone(&fans));
    octo.on_set_fan(move |_, key, value| {
        seen.borrow_mut().push(value);
        let mut fan = kept.row_data(0).expect("the fan");
        match key.as_str() {
            "power" => fan.power = value,
            "fallback-power" => fan.fallback = value,
            other => panic!("{other} was set"),
        }
        kept.set_row_data(0, fan);
    });
    show(&app, Page::Fans);
    let sent = || heard.borrow_mut().drain(..).collect::<Vec<i32>>();

    for (label, mode) in [("Output power", 0), ("Fallback power in %", 2)] {
        let shown = FanConfig {
            mode,
            ..fans.row_data(0).expect("the fan")
        };
        fans.set_row_data(0, shown);
        update_timers_and_animations();
        let place = |value| handle(&app, label, value, 10_000.0).0;
        let (held, left, travel) = handle(&app, label, 8000, 10_000.0);
        let far = LogicalPosition::new(left + 20.0, held.y);
        click(&app, far);
        assert_eq!(sent(), [7900], "{label}: one click, one step, one write");
        pull(&app, far, LogicalPosition::new(left + 5.0, held.y));
        assert_eq!(sent(), [7800], "{label}: the held button drags nothing");
        click(&app, LogicalPosition::new(left + travel, held.y));
        assert_eq!(sent(), [7900], "{label}: to the right");

        for (key, value) in [
            (Key::LeftArrow, 7890),
            (Key::RightArrow, 7900),
            (Key::PageDown, 7800),
            (Key::PageUp, 7900),
            (Key::End, 10_000),
            (Key::Home, 0),
        ] {
            type_in(&app, &char::from(key).to_string());
            assert_eq!(sent(), [value], "{label}: the click took the keyboard");
        }
        click(&app, at(&app, "This output drives a pump"));
        type_in(&app, &char::from(Key::PageUp).to_string());
        assert_eq!(sent(), [], "{label}: a click elsewhere takes it away");
        click(&app, LogicalPosition::new(left + travel, held.y));
        type_in(&app, &char::from(Key::End).to_string());
        sent();

        pull(&app, place(10_000), place(4000));
        let dragged = sent();
        assert_eq!(dragged.len(), 1, "{label}: {dragged:?}");
        assert!((3950..=4050).contains(&dragged[0]), "{label}: {dragged:?}");

        let field = ElementHandle::find_by_accessible_label(&app, label)
            .find(|one| one.accessible_role() == Some(AccessibleRole::Spinbox))
            .expect("the field");
        let (corner, size) = (field.absolute_position(), field.size());
        click(
            &app,
            LogicalPosition::new(corner.x + size.width / 3.0, corner.y + size.height / 2.0),
        );
        type_in(&app, &char::from(Key::End).to_string());
        type_in(&app, &char::from(Key::Backspace).to_string().repeat(8));
        type_in(&app, "60");
        click(&app, far);
        assert_eq!(
            sent(),
            [6000, 5900],
            "{label}: the typed number counts first"
        );

        let seen = place(3000);
        click(
            &app,
            LogicalPosition::new(corner.x + size.width / 3.0, corner.y + size.height / 2.0),
        );
        type_in(&app, &char::from(Key::End).to_string());
        type_in(&app, &char::from(Key::Backspace).to_string().repeat(8));
        type_in(&app, "30");
        pull(&app, seen, LogicalPosition::new(left + 5.0, held.y));
        assert_eq!(
            sent(),
            [3000, 2900],
            "{label}: the typed number brings the handle under the pointer, but nobody took it"
        );
    }
}

#[test]
fn a_click_elsewhere_takes_the_arrow_keys_from_the_number_used_before() {
    let app = open();
    let play = app.global::<Play>();
    let slider = PropRow {
        slider: 100,
        ..number()
    };
    let list = PropRow {
        key: "list".into(),
        label: "List".into(),
        kind: 8,
        choices: ModelRc::from(["One".into(), "Two".into(), "Three".into()].as_slice()),
        ..PropRow::default()
    };
    let switch = PropRow {
        key: "switch".into(),
        label: "Switch".into(),
        kind: 3,
        ..PropRow::default()
    };
    let decimal = PropRow {
        key: "decimal".into(),
        label: "Decimal".into(),
        kind: 15,
        ..PropRow::default()
    };
    let rows = [slider, list, switch, decimal];
    play.set_account_settings(ModelRc::from(rows.as_slice()));
    let edits = Edits::default();
    let seen = Rc::clone(&edits);
    play.on_set_account_setting(move |key, value| {
        seen.borrow_mut().push((key.to_string(), value.to_string()));
    });
    show(&app, Page::Accounts);
    let key = |key: Key| type_in(&app, &char::from(key).to_string());

    let named = |role| {
        let found = ElementHandle::find_by_accessible_label(&app, "Number")
            .find(|field| field.accessible_role() == Some(role))
            .expect("the field and its slider");
        let (corner, size) = (found.absolute_position(), found.size());
        LogicalPosition::new(corner.x + size.width / 3.0, corner.y + size.height / 2.0)
    };
    let (field, slider) = (
        named(AccessibleRole::Spinbox),
        named(AccessibleRole::Slider),
    );
    let decimal = at(&app, "Decimal");
    for (place, name, typed) in [
        (field, "number", Some("42")),
        (field, "number", None),
        (slider, "number", None),
        (decimal, "decimal", Some("4.5")),
    ] {
        click(&app, place);
        if let Some(typed) = typed {
            type_over(&app, typed);
        }
        key(Key::UpArrow);
        update_timers_and_animations();
        assert!(!edits.borrow().is_empty(), "the keys belong to the number");
        edits.borrow_mut().clear();

        if let Some(typed) = typed {
            type_over(&app, typed);
            click(&app, at(&app, "Switch"));
            check(&edits, &[(name, typed), ("switch", "1")]);
        } else {
            click(&app, at(&app, "Switch"));
            check(&edits, &[("switch", "1")]);
        }
        key(Key::UpArrow);
        key(Key::PageDown);
        check(&edits, &[]);

        click(&app, place);
        edits.borrow_mut().clear();
        click(&app, at(&app, "List"));
        key(Key::DownArrow);
        key(Key::Return);
        check(&edits, &[("list", "1")]);
        key(Key::UpArrow);
        key(Key::PageDown);
        check(&edits, &[]);
    }

    // Tab goes on from the number left by the click.
    click(&app, field);
    click(&app, at(&app, "Switch"));
    check(&edits, &[("switch", "1")]);
    type_in(&app, "\t");
    key(Key::End);
    check(&edits, &[("number", "100")]);
}

#[test]
fn a_click_elsewhere_takes_the_arrow_keys_from_both_power_limits() {
    let app = open();
    app.window().set_size(LogicalSize::new(1600.0, 2400.0));
    let octo = app.global::<Octo>();
    let fan = FanConfig {
        pump: true,
        mode: 2,
        min_power: 4000,
        max_power: 10_000,
        ..FanConfig::default()
    };
    let fans = Rc::new(VecModel::from(vec![fan]));
    octo.set_connected(true);
    octo.set_fans(ModelRc::from(Rc::clone(&fans)));
    octo.set_fans_live(ModelRc::from([FanLive::default()].as_slice()));
    let limits = Edits::default();
    let seen = Rc::clone(&limits);
    octo.on_set_power_range(move |_, low, high| {
        seen.borrow_mut().push((low.to_string(), high.to_string()));
    });
    show(&app, Page::Fans);
    let key = |key: Key| type_in(&app, &char::from(key).to_string());
    let field = ElementHandle::find_by_accessible_label(&app, "Minimum power in %")
        .find(|one| one.accessible_role() == Some(AccessibleRole::Spinbox))
        .expect("the field");
    let (corner, size) = (field.absolute_position(), field.size());
    let field = LogicalPosition::new(corner.x + size.width / 3.0, corner.y + size.height / 2.0);

    for (tabs, expected) in [(1, ("3900", "10000")), (2, ("4000", "9900"))] {
        click(&app, field);
        type_in(&app, &"\t".repeat(tabs));
        key(Key::DownArrow);
        check(&limits, &[expected]);
        click(&app, at(&app, "This output drives a pump"));
        key(Key::DownArrow);
        key(Key::PageDown);
        check(&limits, &[]);
    }
}
