use std::cell::RefCell;
use std::rc::Rc;

use coldplate_views::{
    AppWindow, BlockRow, FanConfig, FanLive, ItemRow, Numbers, Octo, Page, Play, Press, PropRow,
    TypedNumber,
};
use i_slint_backend_testing::{ElementHandle, init_no_event_loop};
use slint::platform::{PointerEventButton, WindowEvent, update_timers_and_animations};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, Model, ModelRc, VecModel};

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
    press.invoke_at(position.x, position.y);
    update_timers_and_animations();
    press.set_asking(!app.global::<Octo>().get_alarm_question().is_empty());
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
        let mut fan = fans.row_data(0).expect("the fan");
        if key != "minimum-power" {
            assert!(!weak.unwrap().global::<Press>().get_held());
            return;
        }
        if fan.pump {
            weak.unwrap()
                .global::<Octo>()
                .set_alarm_question("Review".into());
        } else {
            (fan.min_power, fan.can_stop, fan.pump) = (value, value == 0, value == 0);
            fans.set_row_data(0, fan);
        }
    });
    let seen = Rc::clone(&heard);
    octo.on_set_pump(move |_, on| seen.borrow_mut().push(("pump".into(), on.into())));
    let seen = Rc::clone(&heard);
    octo.on_copy_fan_to_profiles(move |_| seen.borrow_mut().push(("copy".into(), 0)));
    show(&app, Page::Fans);
    let hold = "Never go below the minimum";
    for (typed, label, key, confirmed) in [
        ("2000", hold, "hold-minimum-power", true),
        ("0", hold, "hold-minimum-power", true),
        ("3000", "Power preset", "mode", false),
        ("3100", hold, "hold-minimum-power", true),
        ("3200", "This output drives a pump", "pump", true),
        (
            "3300",
            "Copy to the Other Device Profiles\u{2026}",
            "copy",
            true,
        ),
        ("3400", "Power preset", "mode", true),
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
        let number = (
            "minimum-power".to_string(),
            typed.parse().expect("a number"),
        );
        let press = app.global::<Press>();
        if !octo.get_alarm_question().is_empty() {
            assert_eq!(heard.borrow().as_slice(), std::slice::from_ref(&number));
            octo.set_alarm_question("".into());
            press.set_follow(if confirmed { press.get_waiting() } else { 0 });
        }
        update_timers_and_animations();
        let mut expected = vec![number];
        expected.extend(confirmed.then(|| (key.to_string(), 0)));
        assert_eq!(heard.borrow_mut().drain(..).collect::<Vec<_>>(), expected);
    }
}
