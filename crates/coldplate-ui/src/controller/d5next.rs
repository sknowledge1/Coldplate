mod backup;
mod control;
mod display;
mod page;
mod profile;
mod source;

use coldplate_engine::fans::factors_choice;
use coldplate_engine::readings::Source;
use coldplate_ipc::d5next::{
    Calibration, Edit, FanEdit, Lighting, LightingEdit, PumpEdit, Snapshot,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{D5_NEXT_EFFECTS_SINCE, Request};
use coldplate_proto::d5next::{Channel, LIGHT_EFFECTS, Mode, Settings};
use coldplate_proto::octo::{Effect, Hsv};
use slint::{ComponentHandle, SharedString};

use super::{Awaiting, Controller, props, quadro, rgbpx};
use crate::pages::palette::Colour;
use crate::{App, D5Lighting, D5Setup, DeviceView, FanConfig, FanSetup, OtherDevice};
use page::Group;

#[derive(Default)]
pub(super) struct State {
    serial: Option<String>,
    query: u32,
    view: Option<DeviceView>,
    draft: Option<Settings>,
    snapshot: Option<Box<Snapshot>>,
    backup: Option<backup::Preview>,
}

fn update_for_pages() -> String {
    tr("Update the Coldplate service to change these D5 NEXT settings.")
}

fn lights(settings: &Settings, protocol: u32) -> D5Lighting {
    let record = settings.led_record();
    let choices = LIGHT_EFFECTS.map(|e| SharedString::from(rgbpx::effect_name(e)));
    let selected = LIGHT_EFFECTS.iter().position(|e| e.code() == record.effect);
    let rainbow = record.effect == Effect::RotatingRainbow.code();
    let mut rows = Vec::new();
    if rainbow {
        rgbpx::effect_rows(&record, Effect::RotatingRainbow, false, &mut rows);
    }
    let row = |key: &str| {
        rows.iter()
            .find(|row| row.key == key)
            .cloned()
            .unwrap_or_default()
    };
    let colour = record.colours[0];
    D5Lighting {
        enabled: settings.leds_enabled(),
        brightness: settings.led_brightness().into(),
        effects: choices.as_slice().into(),
        selected: selected.map_or(-1, |i| i as i32),
        effect: selected.map_or_else(
            || rgbpx::code_name(record.effect).into(),
            |i| choices[i].clone(),
        ),
        colour: crate::PropRow {
            number: selected.map_or(0, |i| rgbpx::preview::ringed(LIGHT_EFFECTS[i])),
            ..props::with_help(
                props::colour_row(
                    "colour",
                    &tr("Base colour"),
                    rgbpx::shown_colour(Lighting::base_colour(settings, protocol)),
                ),
                &if protocol < D5_NEXT_EFFECTS_SINCE {
                    tr(
                        "Picking a colour also sets the brightness for all LEDs. Some effects ignore the base colour.",
                    )
                } else {
                    tr("Some effects ignore the base colour.")
                },
            )
        },
        hue: colour.hue.into(),
        saturation: colour.saturation.into(),
        value: colour.value.into(),
        known: settings.can_edit_led_effect(),
        effects_editable: protocol >= D5_NEXT_EFFECTS_SINCE,
        rainbow,
        speed: row("p0"),
        range: row("p1"),
        reverse: row("flag2"),
    }
}

fn lighting_change(
    snapshot: &Snapshot,
    draft: &Settings,
    protocol: u32,
    field: &str,
    value: &str,
) -> Result<Settings, String> {
    let invalid = || tr("Read the D5 NEXT settings again.");
    let restore = |saved: &Option<Lighting>| {
        let saved = saved.as_ref().ok_or_else(invalid)?;
        if saved.record.is_none() && saved.effect != draft.led_record().effect {
            return Err(update_for_pages());
        }
        saved.apply_to(draft)
    };
    let mut enabled = draft.leds_enabled();
    let mut brightness = draft.led_brightness();
    let mut record = draft.led_record();
    match field {
        "previous" => return restore(&snapshot.previous_lighting),
        "original" => return restore(&snapshot.original_lighting),
        "discard" => return snapshot.current().ok_or_else(invalid),
        "back" | "review" => (),
        "enabled" => enabled = value.parse().map_err(|_| invalid())?,
        "brightness" => brightness = value.parse().map_err(|_| invalid())?,
        "effect" => {
            let index = value.parse::<usize>().map_err(|_| invalid())?;
            let effect = LIGHT_EFFECTS.get(index).ok_or_else(invalid)?;
            let stored = snapshot.current().ok_or_else(invalid)?;
            return Lighting::with_effect(draft, &stored, *effect);
        }
        "colour" => {
            let rgb = Colour::parse(value)
                .filter(|c| c.alpha() == 255)
                .ok_or_else(|| tr("Choose a colour or enter it as #RRGGBB."))?;
            if rgb != rgbpx::shown_colour(Lighting::base_colour(draft, protocol)) {
                let colour = Hsv::from_rgb(rgb.red(), rgb.green(), rgb.blue());
                return Lighting::with_base_colour(draft, protocol, colour);
            }
        }
        "p0" | "p1" if record.effect == Effect::RotatingRainbow.code() => {
            record.parameters[usize::from(field == "p1")] = value
                .parse()
                .ok()
                .filter(|v| (0..=100).contains(v))
                .ok_or_else(invalid)?;
        }
        "flag2" if record.effect == Effect::RotatingRainbow.code() => {
            record.flags = match value {
                "1" => record.flags | 2,
                "0" => record.flags & !2,
                _ => return Err(invalid()),
            };
        }
        _ => return Err(invalid()),
    }
    draft.with_lighting(enabled, brightness, &record)
}

fn output(settings: &Settings, channel: Channel) -> FanSetup {
    let control = settings.control(channel);
    let setup = settings.setup(channel);
    let source = control.source.0;
    let factors = control.factors.map(i32::from);
    let [p, i, d, reset_time, hysteresis] = factors;
    let config = FanConfig {
        pump: channel == Channel::Pump,
        mode: match control.mode {
            Mode::PowerPreset => 0,
            Mode::TargetTemperature => 1,
            Mode::Curve => 2,
            Mode::Flow => 3,
            Mode::Other(n) => i32::from(n),
        },
        power: control.power_centipercent.into(),
        source: source.into(),
        source_name: match source {
            0 => tr("Coolant"),
            n @ 1..=8 => trf("Software sensor {0}", &[&n]),
            65535 => tr("None"),
            _ => tr("Unknown"),
        }
        .into(),
        target: control.target_centidegrees.into(),
        p,
        i,
        d,
        reset_time,
        hysteresis,
        speed_choice: factors_choice(factors) as i32,
        flow_target: control.flow_decilitres.unwrap_or_default().into(),
        startup: control.curve_start_centidegrees.into(),
        hold_min: setup.hold_minimum.unwrap_or_default(),
        start_boost: setup.start_boost.unwrap_or_default(),
        min_power: setup.minimum_centipercent.into(),
        max_power: setup.maximum_centipercent.into(),
        fallback: setup.fallback_centipercent.into(),
        chart_max: setup.chart_maximum_rpm.into(),
        ..Default::default()
    };
    let mut curve = quadro::with_curve(
        config,
        control
            .curve
            .iter()
            .map(|p| p.centidegrees.into())
            .collect(),
        control
            .curve
            .iter()
            .map(|p| p.centipercent.into())
            .collect(),
    );
    if control
        .curve
        .windows(2)
        .any(|pair| pair[0].centidegrees >= pair[1].centidegrees)
        || control.curve.iter().any(|p| p.centipercent > 10_000)
    {
        curve.points = Default::default();
    }
    curve
}

impl Controller {
    pub(super) fn clear_d5(&mut self) {
        self.d5.backup = None;
        self.d5.snapshot = None;
        self.d5.draft = None;
        if self.d5.serial.take().is_some()
            && let Some(window) = self.window.upgrade()
        {
            window.global::<App>().set_d5_setup(D5Setup::default());
        }
    }

    pub(super) fn d5_channel(&self, app: &App) -> Option<(String, i32, f32)> {
        let prefix = Source::d5next(self.d5.serial.as_ref()?).prefix;
        let setup = app.get_d5_setup();
        let (part, output) = match self.d5.view? {
            DeviceView::Pump => ("pump", setup.pump),
            DeviceView::Fans => ("fan", setup.fan),
            _ => return None,
        };
        let top = output.fan.chart_max;
        Some((format!("{prefix}{part}"), top, super::CURRENT_TOP))
    }

    pub(super) fn follow_d5(&mut self, app: &App, selected: Option<&OtherDevice>) {
        let Some(device) = selected.filter(|d| {
            d.d5next
                && app.get_service_connected()
                && app.get_can_read_d5()
                && ((app.get_other_view() == DeviceView::Details && app.get_can_light_d5())
                    || matches!(
                        app.get_other_view(),
                        DeviceView::Pump
                            | DeviceView::Fans
                            | DeviceView::Alarms
                            | DeviceView::Display
                            | DeviceView::Profiles
                            | DeviceView::Sensors
                            | DeviceView::Rgbpx
                    ))
        }) else {
            self.clear_d5();
            return;
        };
        let view = app.get_other_view();
        if self.d5.serial.as_deref() != Some(device.serial.as_str()) || self.d5.view != Some(view) {
            if self.d5.serial.as_deref() != Some(device.serial.as_str()) {
                self.clear_d5();
            } else {
                self.d5.draft = None;
                self.close_d5();
            }
            self.d5.serial = Some(device.serial.to_string());
            self.d5.view = Some(view);
            if view != DeviceView::Sensors || app.get_can_calibrate_d5() {
                self.read_d5();
            }
        }
    }

    pub(super) fn read_d5(&mut self) {
        if let (Some(window), Some(serial)) = (self.window.upgrade(), self.d5.serial.clone()) {
            self.d5.snapshot = None;
            self.d5.draft = None;
            self.d5.query = self.d5.query.wrapping_add(1);
            let query = self.d5.query;
            window.global::<App>().set_d5_setup(D5Setup {
                reading: true,
                ..Default::default()
            });
            self.send(
                Request::ReadD5NextSettings { serial, query },
                Awaiting::D5Settings(query),
            );
        }
    }

    pub(super) fn d5_changed(&mut self, serial: &str) {
        let (Some(window), Some(shown)) = (
            self.window.upgrade(),
            self.d5.snapshot.as_ref().and_then(|state| state.current()),
        ) else {
            return;
        };
        let setup = window.global::<App>().get_d5_setup();
        let edited = self.d5.draft.as_ref().is_some_and(|draft| *draft != shown)
            || setup.draft != setup.offset
            || setup.review;
        if self.d5.serial.as_deref() == Some(serial) && !setup.reading && !edited {
            self.read_d5();
        }
    }

    fn close_d5(&mut self) {
        if let Some(window) = self.window.upgrade() {
            self.d5.snapshot = None;
            window.global::<App>().set_d5_setup(D5Setup::default());
        }
    }

    pub(super) fn draft_d5(&mut self, value: i32) {
        let (Some(window), Some(snapshot), Ok(offset)) = (
            self.window.upgrade(),
            &self.d5.snapshot,
            i16::try_from(value),
        ) else {
            return;
        };
        let app = window.global::<App>();
        let mut setup = app.get_d5_setup();
        if setup.reading || setup.review {
            return;
        }
        setup.draft = value;
        setup.saved = false;
        setup.warning = if value == setup.offset {
            SharedString::default()
        } else {
            snapshot.calibrated(offset).err().unwrap_or_default().into()
        };
        app.set_d5_setup(setup);
    }

    pub(super) fn follow_d5_coolant(&mut self) {
        let (Some(window), Some(serial), Some(DeviceView::Sensors)) =
            (self.window.upgrade(), &self.d5.serial, self.d5.view)
        else {
            return;
        };
        let app = window.global::<App>();
        let mut setup = app.get_d5_setup();
        let prefix = Source::d5next(serial).prefix;
        let live = |key| self.reading_raw(&format!("host/{prefix}{key}"));
        if setup.reading || live("firmware").is_none() {
            return;
        }
        let coolant = live("coolant").map(|value| (value * 100.0).round() as i16);
        let Some(snapshot) = &mut self.d5.snapshot else {
            return;
        };
        if snapshot.coolant == coolant {
            return;
        }
        snapshot.coolant = coolant;
        setup.coolant = coolant.unwrap_or_default().into();
        setup.has_coolant = coolant.is_some();
        if setup.draft != setup.offset {
            setup.warning = i16::try_from(setup.draft)
                .ok()
                .and_then(|offset| snapshot.calibrated(offset).err())
                .unwrap_or_default()
                .into();
        }
        app.set_d5_setup(setup);
    }

    pub(super) fn review_d5(&mut self, review: bool) {
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            let mut setup = app.get_d5_setup();
            setup.review =
                review && !setup.reading && setup.draft != setup.offset && setup.warning.is_empty();
            app.set_d5_setup(setup);
        }
    }

    pub(super) fn save_d5(&mut self) {
        let (Some(window), Some(snapshot), Some(serial)) = (
            self.window.upgrade(),
            &self.d5.snapshot,
            self.d5.serial.clone(),
        ) else {
            return;
        };
        let app = window.global::<App>();
        let setup = app.get_d5_setup();
        if self.d5.view != Some(DeviceView::Sensors)
            || !setup.review
            || setup.reading
            || !app.get_can_calibrate_d5()
            || !app.get_service_connected()
        {
            return;
        }
        let Ok(offset) = i16::try_from(setup.draft) else {
            return;
        };
        if snapshot.calibrated(offset).is_err() {
            return;
        }
        let edit = Calibration {
            read: self.d5.query,
            offset,
        };
        let query = self.d5.query.wrapping_add(1);
        self.d5.query = query;
        app.set_d5_setup(D5Setup {
            reading: true,
            saving: true,
            ..setup
        });
        self.send(
            Request::CalibrateD5Next {
                serial,
                query,
                edit,
            },
            Awaiting::D5Settings(query),
        );
    }

    pub(super) fn edit_d5_light(&mut self, field: &str, value: &str) {
        let (Some(window), Some(snapshot), Some(draft)) =
            (self.window.upgrade(), &self.d5.snapshot, &mut self.d5.draft)
        else {
            return;
        };
        let app = window.global::<App>();
        let mut setup = app.get_d5_setup();
        if setup.reading
            || !app.get_can_light_d5()
            || self.d5.view != Some(DeviceView::Rgbpx)
            || app.get_other_view() != DeviceView::Rgbpx
            || (setup.review && field != "back")
        {
            return;
        }
        let Some(before) = snapshot.current() else {
            return;
        };
        let protocol = self.protocol;
        let result = lighting_change(snapshot, draft, protocol, field, value).and_then(|next| {
            if protocol < D5_NEXT_EFFECTS_SINCE && Lighting::needs_record(&before, &next) {
                return Err(update_for_pages());
            }
            *draft = next;
            if *draft != before {
                snapshot.lighting(&Lighting::from(&*draft))?;
            }
            Ok(())
        });
        setup.saved = false;
        setup.lights_changed = *draft != before;
        setup.lights = lights(draft, protocol);
        setup.light_changes = profile::effect_rows(&before, draft).as_slice().into();
        setup.warning = result.err().unwrap_or_default().into();
        setup.review = field == "review" && setup.lights_changed && setup.warning.is_empty();
        app.set_d5_setup(setup);
    }

    pub(super) fn save_d5_control(&mut self, confirmed: Option<bool>) {
        let (Some(window), Some(snapshot), Some(draft), Some(serial)) = (
            self.window.upgrade(),
            &self.d5.snapshot,
            &self.d5.draft,
            self.d5.serial.clone(),
        ) else {
            return;
        };
        let app = window.global::<App>();
        let setup = app.get_d5_setup();
        if !app.get_service_connected()
            || self.d5.view != Some(app.get_other_view())
            || !setup.review
            || setup.reading
            || !setup.warning.is_empty()
        {
            return;
        }
        let Some(before) = snapshot.current() else {
            return;
        };
        let read = self.d5.query;
        let edit = match (app.get_other_view(), confirmed) {
            (DeviceView::Fans, Some(confirm_fan)) if app.get_can_edit_d5_fan() => {
                Edit::Fan(FanEdit {
                    read,
                    changes: control::changes(Channel::Fan, &before, draft),
                    confirm_fan,
                })
            }
            (DeviceView::Pump, Some(confirm_pump)) if app.get_can_edit_d5_pump() => {
                Edit::Pump(PumpEdit {
                    read,
                    changes: control::changes(Channel::Pump, &before, draft),
                    confirm_pump,
                })
            }
            (DeviceView::Rgbpx, None) if app.get_can_light_d5() => Edit::Lighting(LightingEdit {
                read,
                lighting: Lighting::from(draft),
            }),
            (view, None) => match Group::of(view).filter(|group| group.editable(&app)) {
                Some(group) => group.edit(read, &before, draft),
                None => return,
            },
            _ => return,
        };
        if edit.apply(snapshot).as_ref() != Ok(draft) {
            return;
        }
        let query = self.d5.query.wrapping_add(1);
        let request = match &edit {
            Edit::Alarms(page) if !app.get_can_edit_d5_pages() => {
                let Some(edit) = page.only_alarm_limit(snapshot) else {
                    return;
                };
                Request::SetD5NextAlarmLimit {
                    serial,
                    query,
                    edit,
                }
            }
            _ => edit.request(serial, query),
        };
        self.d5.query = query;
        app.set_d5_setup(D5Setup {
            reading: true,
            saving: true,
            ..setup
        });
        self.send(request, Awaiting::D5Settings(query));
    }

    pub(super) fn d5_failure(&mut self, query: u32, message: String) {
        if self.d5.serial.is_some()
            && self.d5.query == query
            && let Some(window) = self.window.upgrade()
        {
            self.d5.snapshot = None;
            window.global::<App>().set_d5_setup(D5Setup {
                problem: message.into(),
                ..Default::default()
            });
        }
    }

    pub(super) fn d5_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: Result<Box<Snapshot>, String>,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if self.d5.serial.as_deref() != Some(serial)
            || self.d5.query != query
            || !app.get_d5_setup().reading
        {
            return;
        }
        let mut snapshot = match result {
            Err(message) => return self.d5_failure(query, message),
            Ok(value) => value,
        };
        snapshot.retain_verified_controls();
        if !app.get_can_edit_d5_pages() {
            snapshot.use_alarm_limits_only();
        }
        let Some(settings) = snapshot.current() else {
            return self.d5_failure(
                query,
                tr("Coldplate could not verify the D5 NEXT settings. Read them again."),
            );
        };
        let setup = app.get_d5_setup();
        if setup.saving
            && !self.d5.snapshot.as_ref().is_some_and(|old| {
                old.firmware == snapshot.firmware
                    && old.power_cycles == snapshot.power_cycles
                    && match &self.d5.draft {
                        Some(draft) => draft == &settings,
                        None => old.calibrated(setup.draft as i16).as_ref() == Ok(&settings),
                    }
            })
        {
            let message = if self.d5.view == Some(DeviceView::Alarms) {
                tr(
                    "The D5 NEXT alarm change is unconfirmed. The new settings may be active and may persist after a restart. Check cooling and read the pump again before making another change.",
                )
            } else {
                tr(
                    "The D5 NEXT save is unconfirmed. Check cooling and read the pump again before making another change.",
                )
            };
            return self.d5_failure(query, message);
        }
        let fan_page = self.d5.view == Some(DeviceView::Fans) && app.get_can_edit_d5_fan();
        let pump_page = self.d5.view == Some(DeviceView::Pump) && app.get_can_edit_d5_pump();
        let light_page = matches!(self.d5.view, Some(DeviceView::Rgbpx | DeviceView::Details));
        let group = self.d5.view.and_then(Group::of);
        self.d5.draft = (fan_page
            || pump_page
            || group.is_some_and(|group| group.editable(&app))
            || (self.d5.view == Some(DeviceView::Rgbpx) && app.get_can_light_d5()))
        .then(|| settings.clone());
        let lighting = if light_page {
            lights(&settings, self.protocol)
        } else {
            D5Lighting::default()
        };
        let mut next = D5Setup {
            saved: setup.saving,
            session: query as i32,
            lights_previous: snapshot.previous_lighting.is_some(),
            lights_original: snapshot.original_lighting.is_some(),
            lights: lighting.clone(),
            stored_lights: lighting,
            fan_previous: !snapshot.previous_fan.is_empty(),
            fan_original: !snapshot.original_fan.is_empty(),
            fan_problem: control::problem(fan_page, &settings, Channel::Fan),
            pump_previous: !snapshot.previous_pump.is_empty(),
            pump_original: !snapshot.original_pump.is_empty(),
            pump_problem: if pump_page
                && settings.control(Channel::Pump).mode == Mode::Flow
                && !app.get_can_edit_d5_pages()
            {
                update_for_pages().into()
            } else {
                control::problem(pump_page, &settings, Channel::Pump)
            },
            draft: settings.coolant_correction_centidegrees().into(),
            previous: snapshot.previous.unwrap_or_default().into(),
            has_previous: snapshot.previous.is_some(),
            coolant: snapshot.coolant.unwrap_or_default().into(),
            has_coolant: snapshot.coolant.is_some(),
            original: snapshot.original.unwrap_or_default().into(),
            has_original: snapshot.original.is_some(),
            has_alarms: snapshot.alarms.is_some(),
            firmware_note: coldplate_proto::versions::D5_NEXT
                .note(snapshot.firmware)
                .unwrap_or_default()
                .into(),
            firmware: snapshot.firmware.into(),
            offset: settings.coolant_correction_centidegrees().into(),
            pump: output(&settings, Channel::Pump),
            fan: output(&settings, Channel::Fan),
            ..Default::default()
        };
        control::show_lowest(&mut next, &settings, &settings);
        if let Some(group) = group {
            group.open(&mut next, &snapshot, &settings);
        }
        profile::open(&mut next, &snapshot, &settings);
        app.set_d5_setup(next);
        self.d5.snapshot = Some(snapshot);
        self.refresh_other_readings();
        if self.d5.view == Some(DeviceView::Details) {
            self.show_d5_backup();
        }
    }
}
