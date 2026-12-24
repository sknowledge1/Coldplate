use coldplate_engine::fans::CONTROLLER_SPEEDS;
use coldplate_ipc::Request;
use coldplate_ipc::d5next::{
    Lighting, LightingField, ProfileEdit, ProfileKeep, Snapshot, changes_fan,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{Channel, FanField, LED_PLACE_LEN, Mode, Settings};
use coldplate_proto::octo::{Effect, Hsv, LedRecord};
use slint::ComponentHandle;

use super::super::{Awaiting, Controller, rgbpx, time_text};
use super::page::Group;
use super::{control, output};
use crate::{App, D5PageChange, D5Setup, DeviceView, ProfileInfo};

fn row(page: &str, change: D5PageChange) -> D5PageChange {
    D5PageChange {
        // i18n: {0} is a page of a device, such as Pump, {1} a setting on that page
        label: trf("{0}: {1}", &[&page, &change.label]).into(),
        ..change
    }
}

fn text(label: String, before: String, after: String) -> D5PageChange {
    D5PageChange {
        label: label.into(),
        before: before.into(),
        after: after.into(),
        ..Default::default()
    }
}

fn percent(raw: i32) -> String {
    format!("{}.{:02} %", raw / 100, raw % 100)
}

fn mode_name(raw: i32) -> String {
    match raw {
        0 => tr("Power preset"),
        1 => tr("Target temperature"),
        2 => tr("Curve controller"),
        3 => tr("Flow"),
        _ => tr("Unknown"),
    }
}

fn speed_name(factors: [u16; 5]) -> String {
    let [p, i, d, reset_time, hysteresis] = factors.map(i32::from);
    let factors = (p, i, d, reset_time, hysteresis);
    match CONTROLLER_SPEEDS.iter().position(|speed| *speed == factors) {
        // i18n: the fastest of five speeds a controller reacts at; +2 counts the steps above normal
        Some(0) => tr("Fastest (+2)"),
        // i18n: a speed a controller reacts at, one step above normal
        Some(1) => tr("Faster (+1)"),
        // i18n: the middle one of five speeds a controller reacts at
        Some(2) => tr("Normal speed"),
        // i18n: a speed a controller reacts at, one step below normal
        Some(3) => tr("Slower (−1)"),
        // i18n: the slowest of five speeds a controller reacts at
        Some(_) => tr("Slowest (−2)"),
        None => {
            let reset_time = format!("{:.1}", f64::from(reset_time) / 10.0);
            let hysteresis = format!("{:.2}", f64::from(hysteresis) / 100.0);
            format!("P {p}, I {i}, D {d}, {reset_time} s, {hysteresis} K")
        }
    }
}

fn control_rows(channel: Channel, before: &Settings, after: &Settings) -> Vec<D5PageChange> {
    let mut rows = Vec::new();
    for field in FanField::all(channel) {
        let (from, to) = (field.get_on(channel, before), field.get_on(channel, after));
        if from == to {
            continue;
        }
        let shown = |raw| match field {
            FanField::Mode => mode_name(raw),
            _ => percent(raw),
        };
        rows.push(D5PageChange {
            from,
            to,
            temperature: field.temperature(),
            flow: field == FanField::Flow,
            ..text(control::label(field), shown(from), shown(to))
        });
    }
    let (was, is) = (output(before, channel).fan, output(after, channel).fan);
    if was.source != is.source {
        rows.push(text(
            tr("Data source"),
            was.source_name.into(),
            is.source_name.into(),
        ));
    }
    let (from, to) = (
        before.control(channel).factors,
        after.control(channel).factors,
    );
    if from != to {
        rows.push(text(
            tr("Controller speed"),
            speed_name(from),
            speed_name(to),
        ));
    }
    let shown = |on: bool| if on { tr("On") } else { tr("Off") };
    for (label, from, to) in [
        (
            tr("Never go below the minimum (unconfirmed)"),
            was.hold_min,
            is.hold_min,
        ),
        (
            tr("Full power until it turns (unconfirmed)"),
            was.start_boost,
            is.start_boost,
        ),
    ] {
        if from != to {
            rows.push(text(label, shown(from), shown(to)));
        }
    }
    if was.chart_max != is.chart_max {
        rows.push(text(
            tr("Top of the speed scale"),
            trf("{0} rpm", &[&was.chart_max]),
            trf("{0} rpm", &[&is.chart_max]),
        ));
    }
    rows
}

fn colour_name(colour: Hsv) -> String {
    let (red, green, blue) = colour.to_rgb();
    format!("#{red:02X}{green:02X}{blue:02X}")
}

pub(super) fn lighting_rows(before: &Settings, after: &Settings) -> Vec<D5PageChange> {
    let value = |field, settings: &Settings| match field {
        LightingField::Enabled if settings.leds_enabled() => tr("On"),
        LightingField::Enabled => tr("Off"),
        LightingField::Brightness => {
            format!("{:.1} %", f64::from(settings.led_brightness()) / 2.55)
        }
        LightingField::Effect => rgbpx::code_name(settings.led_record().effect),
        LightingField::Colour => colour_name(settings.led_record().colours[0]),
    };
    let mut rows: Vec<_> = Lighting::changes(before, after)
        .into_iter()
        .map(|field| {
            let label = match field {
                LightingField::Enabled => tr("Lighting"),
                LightingField::Brightness => tr("Brightness"),
                LightingField::Effect => tr("Effect"),
                LightingField::Colour => tr("Base colour"),
            };
            text(label, value(field, before), value(field, after))
        })
        .collect();
    rows.extend(effect_rows(before, after));
    rows
}

pub(super) fn effect_rows(before: &Settings, after: &Settings) -> Vec<D5PageChange> {
    let (mut old, new) = (before.led_record(), after.led_record());
    old.colours[0] = new.colours[0];
    if old.to_bytes()[LED_PLACE_LEN..] == new.to_bytes()[LED_PLACE_LEN..] {
        return Vec::new();
    }
    let values = |record: &LedRecord| {
        let mut rows = Vec::new();
        if let Some(effect) = Effect::from_code(record.effect) {
            let random = rgbpx::colours_are_random(record, effect);
            rgbpx::effect_rows(record, effect, random, &mut rows);
        }
        rows.retain(|row| row.key != "colour0");
        rows
    };
    let same = old.effect == new.effect;
    let was = if same { values(&old) } else { Vec::new() };
    let mut rows = Vec::new();
    for row in values(&new) {
        let Some(is) = rgbpx::row_value(&row) else {
            continue;
        };
        let from = was
            .iter()
            .find(|old| old.key == row.key)
            .and_then(rgbpx::row_value)
            .unwrap_or_else(|| "–".to_owned());
        if from != is {
            rows.push(text(row.label.into(), from, is));
        }
    }
    if same && rows.is_empty() {
        rows.push(text(tr("Effect settings"), tr("Saved"), tr("Changed")));
    }
    rows
}

fn changes(before: &Settings, after: &Settings) -> Vec<D5PageChange> {
    let offset = |settings: &Settings| {
        format!(
            "{:.2} K",
            f32::from(settings.coolant_correction_centidegrees()) / 100.0
        )
    };
    let mut sensors = Vec::new();
    if before.coolant_correction_centidegrees() != after.coolant_correction_centidegrees() {
        sensors.push(text(tr("Offset"), offset(before), offset(after)));
    }
    let mut rows: Vec<_> = [
        (tr("Pump"), control_rows(Channel::Pump, before, after)),
        (tr("Fan"), control_rows(Channel::Fan, before, after)),
        ("RGBpx".to_owned(), lighting_rows(before, after)),
        (tr("Sensors"), sensors),
        (tr("Alarms"), Group::Alarms.differences(before, after)),
        (tr("Display"), Group::Display.differences(before, after)),
    ]
    .into_iter()
    .flat_map(|(page, rows)| rows.into_iter().map(move |change| row(&page, change)))
    .collect();
    let named = |offset: &usize| {
        Channel::ALL
            .iter()
            .any(|channel| channel.factors().contains(offset))
    };
    if !before.unexplained_differences(after).iter().all(named) {
        rows.push(text(
            tr("Settings Coldplate does not know"),
            tr("Saved"),
            tr("Changed"),
        ));
    }
    rows
}

fn name(snapshot: &Snapshot, profile: u8) -> String {
    match snapshot
        .profiles
        .get(usize::from(profile).wrapping_sub(1))
        .map(|kept| kept.name.as_str())
    {
        // i18n: {0} is the number of a profile, 1 to 4
        None | Some("") => trf("Profile {0}", &[&profile]),
        Some(name) => name.to_owned(),
    }
}

pub(super) fn open(setup: &mut D5Setup, snapshot: &Snapshot, settings: &Settings) {
    let listed: Vec<_> = (1..)
        .zip(&snapshot.profiles)
        .map(|(number, kept)| ProfileInfo {
            saved: match (kept.saved_at, &kept.settings) {
                (Some(time), Some(_)) => time_text(time),
                // i18n: when a profile of the device was last saved: not yet
                _ => tr("never"),
            }
            .into(),
            name: name(snapshot, number).into(),
            named: !kept.name.is_empty(),
        })
        .collect();
    setup.profiles = listed.as_slice().into();
    setup.profile = settings.profile().unwrap_or_default().into();
    setup.profile_modified = snapshot.differs_from_profile();
}

impl Controller {
    fn d5_profiles(&self) -> Option<(crate::AppWindow, D5Setup)> {
        let window = self.window.upgrade()?;
        let app = window.global::<App>();
        let setup = app.get_d5_setup();
        (app.get_service_connected()
            && app.get_can_keep_d5_profiles()
            && !setup.reading
            && self.d5.view == Some(DeviceView::Profiles)
            && app.get_other_view() == DeviceView::Profiles)
            .then_some((window, setup))
    }

    pub(in crate::controller) fn choose_d5_profile(&mut self, number: i32) {
        let (Some((window, mut setup)), Some(snapshot)) = (self.d5_profiles(), &self.d5.snapshot)
        else {
            return;
        };
        let (Some(before), Ok(profile)) = (snapshot.current(), u8::try_from(number)) else {
            return;
        };
        if profile != 0 && Some(profile) == before.profile() && !setup.profile_modified {
            return;
        }
        let next = if profile == 0 {
            Ok(before.clone())
        } else {
            snapshot.switched(profile)
        };
        setup.saved = false;
        setup.review = profile != 0 && next.is_ok();
        setup.warning = next
            .as_ref()
            .err()
            .map(String::as_str)
            .unwrap_or_default()
            .into();
        let after = next.unwrap_or_else(|_| before.clone());
        setup.profile_chosen = if setup.review { number } else { 0 };
        setup.profile_name = name(snapshot, profile).into();
        setup.page_changes = changes(&before, &after).as_slice().into();
        setup.pump_changes = control::differences(Channel::Pump, &before, &after)
            .as_slice()
            .into();
        setup.pump = output(&after, Channel::Pump);
        setup.fan = output(&after, Channel::Fan);
        setup.fan_changed = changes_fan(&before, &after);
        setup.fan_unsure = after.control(Channel::Fan).mode != Mode::PowerPreset;
        control::show_lowest(&mut setup, &before, &after);
        self.d5.draft = Some(after);
        window.global::<App>().set_d5_setup(setup);
        self.refresh_other_readings();
    }

    pub(in crate::controller) fn switch_d5_profile(
        &mut self,
        confirm_pump: bool,
        confirm_fan: bool,
    ) {
        let (Some((window, setup)), Some(serial)) = (self.d5_profiles(), self.d5.serial.clone())
        else {
            return;
        };
        let Ok(profile) = u8::try_from(setup.profile_chosen) else {
            return;
        };
        if !setup.review || profile == 0 {
            return;
        }
        let edit = ProfileEdit {
            read: self.d5.query,
            profile,
            confirm_pump,
            confirm_fan,
        };
        let query = self.d5.query.wrapping_add(1);
        self.d5.query = query;
        window.global::<App>().set_d5_setup(D5Setup {
            reading: true,
            saving: true,
            ..setup
        });
        self.send(
            Request::SwitchD5NextProfile {
                serial,
                query,
                edit,
            },
            Awaiting::D5Settings(query),
        );
    }

    pub(in crate::controller) fn keep_d5_profile(&mut self, number: i32, name: Option<String>) {
        let (Some((window, setup)), Some(serial), Ok(profile)) = (
            self.d5_profiles(),
            self.d5.serial.clone(),
            u8::try_from(number),
        ) else {
            return;
        };
        if setup.review || self.d5.snapshot.is_none() {
            return;
        }
        let edit = ProfileKeep {
            read: self.d5.query,
            profile,
            name,
        };
        let query = self.d5.query.wrapping_add(1);
        self.d5.query = query;
        window.global::<App>().set_d5_setup(D5Setup {
            reading: true,
            saved: false,
            ..setup
        });
        self.send(
            Request::KeepD5NextProfile {
                serial,
                query,
                edit,
            },
            Awaiting::D5Settings(query),
        );
    }
}
