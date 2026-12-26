use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::octo::EditReview;
use coldplate_ipc::pumps::{
    Marks, Toggle, affected_pump, confirm_feed, follows_set_power, reads_set_power,
};
use coldplate_ipc::{Deed, Event, FanOverride, Request, SettingChange, WebPage, is_pump};
use coldplate_proto::octo::{
    Fan, FanMode, NameSlot, Override, Setting, Settings, alarms_raised_at_once,
};
use serde::Deserialize;

use super::undo::{Holds, Undo};
use super::{Device, Outcome, Port, Session};
use crate::web::PageAsk;
use crate::{curve, fans};

const MOST_PROFILE_NAME: usize = 40;
const OVERRIDE: &str = "override";
const SOURCE: &str = "source";
const PROFILE: &str = "profile";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "do",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum Ask {
    Fan {
        fan: u8,
        key: String,
        value: i32,
    },
    CurvePoint {
        fan: u8,
        point: u8,
        temperature: i32,
        power: i32,
    },
    Curve {
        fan: u8,
        points: Vec<(i32, i32)>,
    },
    MakeCurve {
        fan: u8,
        from: i32,
        to: i32,
        low: i32,
        high: i32,
        shape: i32,
    },
    ControllerSpeed {
        fan: u8,
        speed: i32,
    },
    Controller {
        fan: u8,
        to: u16,
    },
    Source {
        fan: u8,
        mode: i32,
        source: i32,
    },
    Hold {
        fan: u8,
        power: i32,
        #[serde(default)]
        stay: bool,
    },
    Set {
        name: String,
        value: i32,
        #[serde(default)]
        alarm_now: bool,
    },
    Name {
        slot: String,
        name: String,
    },
    SoftwareSource {
        sensor: u8,
        #[serde(default)]
        source: Option<String>,
    },
    SoftwareScale {
        sensor: u8,
        scale: f64,
        offset: f64,
    },
    Pump {
        fan: u8,
        on: bool,
        #[serde(default)]
        unmark: Option<String>,
    },
    Override {
        fan: u8,
        input_offset: f64,
        output_offset: f64,
        output_scale: f64,
    },
    ResetOverride {
        fan: u8,
    },
    Trim {
        offset: f64,
    },
    Input {
        id: String,
        value: f64,
    },
    Press {
        input: String,
        control: String,
    },
    SwitchProfile {
        profile: u8,
        #[serde(default)]
        alarm_now: bool,
    },
    SaveProfile {
        profile: u8,
    },
    RenameProfile {
        profile: u8,
        name: String,
    },
    SwitchGlobal {
        profile: u8,
    },
    EditGlobal {
        profile: u8,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        colour: Option<u32>,
        #[serde(default)]
        device_profile: Option<u8>,
    },
    KeepSettings,
    PutBack,
    Undo {
        id: u64,
    },
}

#[derive(Default)]
pub(super) struct WebState {
    pub(super) shown: (Vec<String>, Option<String>),
    told: Option<Event>,
    pub(super) undo: Vec<Undo>,
    pub(super) changes: u64,
    pub(super) holds: Holds,
    pub(super) rewritten: [bool; Fan::COUNT],
    pub(super) trim: (String, f64),
}

#[derive(Debug, Default, PartialEq)]
pub struct Asked {
    pub outcome: Outcome,
    pub point: Option<usize>,
    pub question: Vec<String>,
    pub switches: Option<u8>,
    pub unmark: Option<String>,
    pub pump_edit: Option<String>,
    pub alarm_edit: Option<String>,
    pub undo: Option<u64>,
}

impl Asked {
    fn refused(message: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::failed(message),
            ..Self::default()
        }
    }
}

fn only_raises(before: &Settings, changes: &[SettingChange]) -> bool {
    changes.iter().all(|change| match change.name.parse() {
        Ok(setting @ Setting::PowerPreset(fan)) => {
            before.mode(fan) == FanMode::PowerPreset && change.value >= before.get(setting)
        }
        Ok(setting @ Setting::Mode(_)) => change.value == before.get(setting),
        _ => false,
    })
}

pub(super) fn changes_of(changes: &[(Setting, i32)]) -> Request {
    Request::SetSettings {
        changes: changes
            .iter()
            .map(|&(setting, value)| SettingChange {
                name: setting.to_string(),
                value,
            })
            .collect(),
    }
}

impl Session {
    pub fn web_wanted(&mut self) -> (WebPage, String) {
        let web = self.config.service.web;
        if web.on && self.config.accounts.web_password.is_empty() {
            self.new_web_password();
        }
        (web, self.config.accounts.web_password.clone())
    }

    pub(super) fn new_web_password(&mut self) -> Outcome {
        let password = match crate::web::new_password() {
            Ok(password) => password,
            Err(error) => {
                // i18n: {0} is what the system said went wrong
                return Outcome::failed(trf("Cannot make a password: {0}", &[&error]));
            }
        };
        let mut changed = self.config.clone();
        changed.accounts.web_password = password;
        match self.commit(changed) {
            Ok(_) => Outcome::done(vec![self.web_event()]),
            Err(message) => Outcome::failed(message),
        }
    }

    pub fn web_is(&mut self, addresses: Vec<String>, problem: Option<String>) -> Vec<Event> {
        let problem = problem.filter(|_| self.config.service.web.on);
        if let Some(problem) = problem.as_ref().filter(|_| problem != self.web.shown.1) {
            // i18n: a line of the event log; {0} says what went wrong
            let line = trf("The web page cannot be served: {0}", &[problem]);
            self.events.note(&line);
        }
        self.web.shown = (addresses, problem);
        let event = self.web_event();
        if self.web.told.as_ref() == Some(&event) {
            return Vec::new();
        }
        self.web.told = Some(event.clone());
        vec![event]
    }

    pub(super) fn web_event(&self) -> Event {
        let web = self.config.service.web;
        Event::WebPage {
            on: web.on,
            port: web.port,
            addresses: self.web.shown.0.clone(),
            password: self.config.accounts.web_password.clone(),
            problem: self.web.shown.1.clone(),
        }
    }

    fn fan_asked(fan: u8) -> Result<Fan, String> {
        Fan::from_number(usize::from(fan)).ok_or_else(|| trf("There is no fan {0}.", &[&fan]))
    }

    fn fan_changes(
        &self,
        fan: Fan,
        key: &str,
        value: i32,
    ) -> Result<(Request, Option<usize>), String> {
        let name = format!("fan{}.{key}", fan.number());
        let setting: Setting = name
            .parse()
            .map_err(|error: coldplate_proto::octo::ParseSettingError| error.to_string())?;
        let device = self
            .device
            .as_ref()
            .ok_or_else(|| tr("No device is connected."))?;
        let marks = self.config.pump_marks.get(&device.info.serial);
        let pump = |other: Fan| {
            let mark = marks
                .and_then(|marks| marks.get(&(other.number() as u8)))
                .copied();
            is_pump(mark, &device.names.get(NameSlot::Fan(other)))
        };
        Ok(match setting {
            Setting::StartBoost(fan) => (
                changes_of(&fans::boost_changes(&device.settings, fan, value, pump)),
                None,
            ),
            Setting::Mode(fan) if matches!(FanMode::try_from(value), Ok(FanMode::Follows(_))) => {
                if fans::follows_itself(&device.settings, fan, value) {
                    return Err(tr("Fans cannot follow each other in a loop."));
                }
                let changes = fans::follow_changes(&device.settings, fan, value, pump);
                (changes_of(&changes), None)
            }
            Setting::CurveTemperature(fan, point) => {
                let curve = fans::curve_of(&device.settings, fan);
                let power = curve[point.index()].1;
                let (moved, at) = curve::with_point_at(&curve, point.index(), (value, power));
                (
                    changes_of(&fans::curve_changes(fan, &curve, &moved)),
                    Some(at),
                )
            }
            setting => (changes_of(&[(setting, value)]), None),
        })
    }

    fn web_edit(
        &self,
        changes: Vec<SettingChange>,
        pump_edit: Option<String>,
        alarm_edit: Option<String>,
    ) -> Result<Request, Box<Asked>> {
        let refused = |message| Box::new(Asked::refused(message));
        let device = self
            .device
            .as_ref()
            .ok_or_else(|| refused(tr("No device is connected.")))?;
        let after = Self::edited_settings(&device.settings, &changes).map_err(refused)?;
        let status = self.reading.0.as_ref();
        let review = EditReview::new(
            &device.info,
            &device.settings,
            &after,
            &device.names,
            &self.pump_mark_list(),
            status,
        );
        let asks_for_pump = !review.pumps.is_empty() && !only_raises(&device.settings, &changes);
        if !review.needed() && pump_edit.is_none() && alarm_edit.is_none() {
            return Ok(Request::SetSettings { changes });
        }
        let code = |kind: &str| {
            let bytes = serde_json::to_vec(&(kind, self.octo_connection, &review))
                .map_err(|error| refused(error.to_string()))?;
            let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &bytes);
            Ok::<_, Box<Asked>>(coldplate_ipc::hex::encode(hash.as_ref()))
        };
        let pumps = code("pump")?;
        let alarms = code("alarm")?;
        if pump_edit.as_ref().is_some_and(|shown| shown != &pumps)
            || alarm_edit.as_ref().is_some_and(|shown| shown != &alarms)
        {
            return Err(refused(tr(
                "The OCTO or its alarm risks changed. Check the settings and review the change again.",
            )));
        }
        if asks_for_pump && pump_edit.is_none() {
            return Err(Box::new(Asked {
                question: review
                    .pumps
                    .iter()
                    .copied()
                    .filter_map(Fan::from_number)
                    .map(affected_pump)
                    .collect(),
                pump_edit: Some(pumps),
                ..Asked::default()
            }));
        }
        if !review.alarms.is_empty() && alarm_edit.is_none() {
            let risks = alarms_raised_at_once(&device.settings, &after, status);
            return Err(Box::new(Asked {
                question: risks.iter().map(ToString::to_string).collect(),
                alarm_edit: Some(alarms),
                ..Asked::default()
            }));
        }
        Ok(Request::EditOcto {
            changes,
            review: Box::new(review),
        })
    }

    fn global_edit(
        &self,
        profile: u8,
        name: Option<String>,
        colour: Option<u32>,
        device_profile: Option<u8>,
    ) -> Result<Request, String> {
        let mut profiles = self.config.play.profiles.clone();
        if !profiles.has(profile) {
            return Err(trf("There is no global profile {0}.", &[&profile]));
        }
        let edited = &mut profiles.profiles[usize::from(profile) - 1];
        if let Some(name) = name {
            let name: String = name.trim().chars().take(MOST_PROFILE_NAME).collect();
            if !name.is_empty() {
                edited.name = name;
            }
        }
        if let Some(colour) = colour {
            edited.colour = Some(colour & 0xFF_FFFF);
        }
        if let Some(loaded) = device_profile {
            let own = |deed: &Deed| matches!(deed, Deed::DeviceProfile { .. });
            let place = edited.actions.iter().position(own);
            edited.actions.retain(|deed| !own(deed));
            if loaded != 0 {
                Self::check_profile(loaded)?;
                let serial = self
                    .device
                    .as_ref()
                    .map(|device| device.info.serial.clone())
                    .unwrap_or_default();
                let deed = Deed::DeviceProfile {
                    profile: loaded,
                    serial,
                };
                let place = place.unwrap_or(0).min(edited.actions.len());
                edited.actions.insert(place, deed);
            }
        }
        Ok(Request::SetGlobalProfiles { profiles })
    }

    fn requests_for(&self, ask: Ask) -> Result<(Vec<Request>, Option<usize>), Box<Asked>> {
        let plain = |request: Request| Ok((vec![request], None));
        let refused = |message: String| Err(Box::new(Asked::refused(message)));
        match ask {
            Ask::Fan { fan, key, value } => Self::fan_asked(fan)
                .and_then(|fan| self.fan_changes(fan, &key, value))
                .map(|(request, point)| (vec![request], point))
                .or_else(refused),
            Ask::Hold { fan, power, .. } => match Self::fan_asked(fan) {
                Ok(fan) => plain(changes_of(&[
                    (Setting::PowerPreset(fan), self.preset_giving(fan, power)),
                    (Setting::Mode(fan), 0),
                ])),
                Err(message) => refused(message),
            },
            Ask::CurvePoint {
                fan,
                point,
                temperature,
                power,
            } => {
                let (fan, device) = match (Self::fan_asked(fan), self.device.as_ref()) {
                    (Ok(fan), Some(device)) => (fan, device),
                    (Err(message), _) => return refused(message),
                    (_, None) => return refused(tr("No device is connected.")),
                };
                let index = usize::from(point);
                if index >= curve::POINTS {
                    return refused(tr("The curve has no such point."));
                }
                let now = fans::curve_of(&device.settings, fan);
                let wanted = (
                    temperature.clamp(curve::LOWEST, curve::HIGHEST),
                    power.clamp(0, 10_000),
                );
                let (moved, at) = curve::with_point_at(&now, index, wanted);
                let changes = changes_of(&fans::curve_changes(fan, &now, &moved));
                Ok((vec![changes], Some(at)))
            }
            Ask::Curve { fan, points } => {
                let fan = match Self::fan_asked(fan) {
                    Ok(fan) => fan,
                    Err(message) => return refused(message),
                };
                let Some(device) = &self.device else {
                    return refused(tr("No OCTO is connected."));
                };
                let now = fans::curve_of(&device.settings, fan);
                let rises = points.windows(2).all(|pair| pair[0].0 <= pair[1].0);
                if points.len() != now.len() || !rises {
                    return refused(tr("The curve ends below where it begins."));
                }
                let wanted: Vec<(i32, i32)> = points
                    .iter()
                    .map(|point| (point.0.clamp(-2_000, 11_000), point.1.clamp(0, 10_000)))
                    .collect();
                plain(changes_of(&fans::curve_changes(fan, &now, &wanted)))
            }
            Ask::MakeCurve {
                fan,
                from,
                to,
                low,
                high,
                shape,
            } => match Self::fan_asked(fan) {
                Ok(fan) => {
                    let limits = curve::LOWEST..=curve::HIGHEST;
                    if !limits.contains(&from) || !limits.contains(&to) || to < from {
                        return refused(tr("The curve ends below where it begins."));
                    }
                    let [low, high] = [low, high].map(|power| power.clamp(0, 10_000));
                    let made = fans::made_curve(fan, from, to, low, high, shape);
                    plain(changes_of(&made))
                }
                Err(message) => refused(message),
            },
            Ask::ControllerSpeed { fan, speed } => match Self::fan_asked(fan) {
                Ok(fan) => plain(changes_of(&fans::speed_changes(fan, speed))),
                Err(message) => refused(message),
            },
            Ask::Set {
                name,
                value,
                alarm_now,
            } => match name.parse::<Setting>() {
                Ok(
                    setting @ (Setting::TemperatureOffset(_)
                    | Setting::FlowPulsesPerLitre
                    | Setting::FlowCorrection),
                ) if !alarm_now => plain(changes_of(&[(setting, value)])),
                _ if alarm_now => refused(tr("Reload the web page and review the change again.")),
                _ => refused(tr("The web page does not change this setting.")),
            },
            Ask::Name { slot, name } => match slot.parse::<NameSlot>() {
                Ok(
                    NameSlot::Fan(_)
                    | NameSlot::TemperatureSensor(_)
                    | NameSlot::Flow
                    | NameSlot::SoftwareSensor(_),
                ) => plain(Request::SetName {
                    slot,
                    name: name.trim().to_string(),
                }),
                _ => refused(tr("The web page does not change this setting.")),
            },
            Ask::SoftwareSource { sensor, source } => plain(Request::SetSoftwareSensor {
                sensor,
                source: source.filter(|source| !source.is_empty()),
                confirmed: false,
            }),
            Ask::SoftwareScale {
                sensor,
                scale,
                offset,
            } => plain(Request::SetSoftwareSensorScale {
                sensor,
                scale,
                offset,
                confirmed: false,
            }),
            Ask::Pump { fan, on, unmark } => {
                let (fan, device) = match (Self::fan_asked(fan), self.device.as_ref()) {
                    (Ok(fan), Some(device)) => (fan, device),
                    (Err(message), _) => return refused(message),
                    (_, None) => return refused(tr("No OCTO is connected.")),
                };
                let marks = self.pump_mark_list();
                match Marks::new(&device.settings, &device.names, &marks).toggle(fan, on) {
                    Toggle::Send(request) => plain(request),
                    Toggle::Ask(question) if unmark.as_ref() == Some(&question.lost().key()) => {
                        plain(question.confirm())
                    }
                    Toggle::Ask(question) => Err(Box::new(Asked {
                        question: question.lost().lines(&device.names),
                        unmark: Some(question.lost().key()),
                        ..Asked::default()
                    })),
                }
            }
            Ask::Override { fan, .. } | Ask::ResetOverride { fan }
                if self
                    .config
                    .play
                    .overrides
                    .get(usize::from(fan).wrapping_sub(1))
                    .is_some_and(|held| held.linked) =>
            {
                refused(tr(
                    "This override follows values of the automation. Change it in the Coldplate window.",
                ))
            }
            Ask::Override {
                fan,
                input_offset,
                output_offset,
                output_scale,
            } => plain(Request::SetOverride {
                fan,
                settings: FanOverride {
                    input_offset,
                    output_offset,
                    output_scale,
                    ..FanOverride::default()
                },
                confirmed: false,
            }),
            Ask::ResetOverride { fan } => plain(Request::SetOverride {
                fan,
                settings: FanOverride::default(),
                confirmed: false,
            }),
            Ask::Input { id, value } => plain(Request::SetInput { id, value }),
            Ask::Press { input, control } => plain(Request::PressControl { input, control }),
            Ask::SwitchProfile { profile, alarm_now } => plain(Request::SwitchProfile {
                profile,
                alarm_now,
                put_back: None,
            }),
            Ask::SaveProfile { profile } => plain(Request::SaveProfile { profile }),
            Ask::RenameProfile { profile, name } => plain(Request::RenameProfile {
                profile,
                name: name.trim().to_string(),
            }),
            Ask::SwitchGlobal { profile } => plain(Request::SwitchGlobalProfile {
                profile,
                again: profile == self.active_profile,
                ask: true,
            }),
            Ask::EditGlobal {
                profile,
                name,
                colour,
                device_profile,
            } => self
                .global_edit(profile, name, colour, device_profile)
                .map(|request| (vec![request], None))
                .or_else(refused),
            Ask::KeepSettings => plain(Request::KeepDeviceSettings { shown: None }),
            Ask::PutBack => match self.changed_notice() {
                Some(notice) => plain(Request::SwitchProfile {
                    profile: notice.profile,
                    alarm_now: false,
                    put_back: None,
                }),
                None => refused(tr("The OCTO has the settings of its profile.")),
            },
            Ask::Source { .. } | Ask::Controller { .. } | Ask::Trim { .. } | Ask::Undo { .. } => {
                refused(tr("The web page does not change this setting."))
            }
        }
    }

    fn pump_question(&self, request: &Request) -> Option<(&'static str, Vec<String>)> {
        match request {
            Request::SetOverride { fan, settings, .. } => {
                let fan = Fan::from_number(usize::from(*fan))?;
                let pump = self.slowed_by_override(fan, settings)?;
                Some((OVERRIDE, vec![affected_pump(pump)]))
            }
            Request::SetSoftwareSensor { .. } | Request::SetSoftwareSensorScale { .. } => {
                let lines = self.slowed_by_feed(request);
                (!lines.is_empty()).then_some((SOURCE, lines))
            }
            _ => None,
        }
    }

    fn slowed_by_feed(&self, request: &Request) -> Vec<String> {
        let Some(device) = self.device.as_ref() else {
            return Vec::new();
        };
        let (feeds, sensors) = (&self.config.software_sensors, &self.config.play.sensors);
        if let Request::SetSoftwareSensor {
            source: Some(id), ..
        } = request
            && reads_set_power(&format!("host/{id}"), feeds, sensors)
        {
            return Vec::new();
        }
        let marks = self.pump_mark_list();
        Marks::new(&device.settings, &device.names, &marks).slowed_by_feed(
            request,
            &self.config.software_sensors,
            &self.config.software_scaling,
            &self.host_sensors,
        )
    }

    pub(super) fn unconfirmed_feed(&self, request: &Request) -> Option<Outcome> {
        let at = |sensor: &u8| usize::from(*sensor).checked_sub(1);
        let sources = &self.config.software_sensors;
        let (index, same, confirmed) = match request {
            Request::SetSoftwareSensor {
                sensor,
                source,
                confirmed,
            } => (at(sensor)?, sources.get(at(sensor)?)? == source, confirmed),
            Request::SetSoftwareSensorScale {
                sensor,
                scale,
                offset,
                confirmed,
            } => {
                let old = self.config.software_scaling.get(at(sensor)?)?;
                let same = (old.scale, old.offset) == (*scale, *offset);
                (at(sensor)?, same, confirmed)
            }
            _ => return None,
        };
        if self.device.is_none() {
            return (sources[index].is_some() && !same)
                .then(|| Outcome::failed(tr("No OCTO is connected.")));
        }
        let lines = self.slowed_by_feed(request);
        (!confirmed && !lines.is_empty()).then(|| Self::needs_confirmation(&lines.join(" ")))
    }

    pub(super) fn slowed_by_override(&self, fan: Fan, next: &FanOverride) -> Option<Fan> {
        let device = self.device.as_ref()?;
        let play = &self.config.play;
        if follows_set_power(next, &self.config.software_sensors, &play.sensors) {
            return None;
        }
        let overrides = &play.overrides;
        let now = overrides.get(fan.index()).cloned().unwrap_or_default();
        let marks = self.pump_mark_list();
        Marks::new(&device.settings, &device.names, &marks).slowed_by_override(fan, &now, next)
    }

    pub(super) fn trim(&self) -> f64 {
        self.trimmed_device().map_or(0.0, |_| self.web.trim.1)
    }

    pub(super) fn trimmed_device(&self) -> Option<&Device> {
        let device = self.device.as_ref()?;
        (device.info.serial == self.web.trim.0).then_some(device)
    }

    fn preset_giving(&self, fan: Fan, power: i32) -> i32 {
        let power = power.clamp(0, 10_000);
        let own = self.own_overrides(&|id| self.read_last(id))[fan.index()];
        let scale = i32::from(own.output_scale);
        if power == 0 || scale == 0 || self.overrides_refused().is_some() {
            return power;
        }
        let offsets = i32::from(own.input_offset) + i32::from(own.output_offset);
        (power * 1000 / scale - offsets).clamp(100, 10_000)
    }

    pub(super) fn end_trim(&mut self) {
        self.web.trim = Default::default();
        self.web.undo.clear();
    }

    fn set_trim(&mut self, offset: f64) -> Asked {
        let Some(device) = &self.device else {
            return Asked::refused(tr("No OCTO is connected."));
        };
        let serial = device.info.serial.clone();
        if let Some(outcome) = self.overrides_refused() {
            return Asked {
                outcome,
                ..Asked::default()
            };
        }
        if Override::typed_offset(offset).is_none() {
            return Asked::refused(tr("An output offset is up to 100 % either way."));
        }
        if self.web.trim.0 != serial {
            self.web.holds.end_apart();
        }
        self.web.trim = (serial, offset);
        self.events.note(&if offset == 0.0 {
            // i18n: a line of the event log
            tr("The web page no longer changes the output of all fans.")
        } else {
            // i18n: a line of the event log; {0} is a number of percent with its sign, such as +10
            trf(
                "The web page changes the output of all fans by {0} %.",
                &[&format!("{offset:+}")],
            )
        });
        Asked {
            outcome: Outcome::done(vec![self.overrides_event()]),
            ..Asked::default()
        }
    }

    pub fn asked(&mut self, ask: PageAsk, port: Option<&mut dyn Port>, now: Instant) -> Asked {
        self.settle_holds();
        let before = self.web.holds.fans;
        let undo = match ask.action {
            Ask::Undo { id } => match self.take_undo(id) {
                Some(undo) => Some(undo),
                // i18n: the answer to the button Undo on the web page after another change was made
                None => return Asked::refused(tr("This change can no longer be undone.")),
            },
            _ => None,
        };
        let hold = match (&ask.action, &self.device) {
            (Ask::Hold { fan, stay, .. }, Some(device)) => Self::fan_asked(*fan)
                .map(|fan| (fan, i32::from(device.settings.mode(fan)), *stay))
                .ok(),
            _ => None,
        };
        let trim = match (&ask.action, &undo) {
            (Ask::Trim { offset }, _) => Some(*offset),
            (_, Some(undo)) => undo.trim,
            _ => None,
        };
        if let Some((fan, mode, stay)) = hold {
            self.remember_hold(fan, mode, stay);
        }
        let trim_before = trim.map(|_| self.trim());
        let (mut asked, back) = match trim {
            Some(offset) => (self.set_trim(offset), None),
            None => self.carry_out(ask, undo.as_ref(), port, now),
        };
        if !asked.outcome.reply.contains(&Event::Done) || asked.switches.is_some() {
            self.web.undo.extend(undo);
            self.web.holds.fans = before;
            return asked;
        }
        if let Some(undo) = undo {
            self.web.holds.go_back(&undo);
        } else if trim.is_some() || back.is_some() {
            asked.undo = Some(self.remember_undo(trim_before, back, before));
        }
        self.tell_holds(&mut asked.outcome.broadcast);
        asked
    }

    fn carry_out(
        &mut self,
        ask: PageAsk,
        undo: Option<&Undo>,
        mut port: Option<&mut dyn Port>,
        now: Instant,
    ) -> (Asked, Option<Vec<Request>>) {
        let found = match undo {
            Some(undo) => Ok((undo.back.clone(), None)),
            None => self.requests_for(ask.action),
        };
        let (requests, point) = match found {
            Ok(found) => found,
            Err(asked) => return (*asked, None),
        };
        let shown = ask.pump_edit.as_deref();
        if let Some((kind, question)) = requests
            .iter()
            .filter_map(|request| self.pump_question(request))
            .find(|(kind, _)| shown != Some(*kind))
        {
            let asked = Asked {
                question,
                pump_edit: Some(kind.into()),
                ..Asked::default()
            };
            return (asked, None);
        }
        let shown = shown.map(str::to_owned);
        let answered = |kind| shown.as_deref() == Some(kind);
        let back = requests
            .iter()
            .map(|request| self.way_back(request))
            .collect();
        let mut asked = Asked {
            point,
            outcome: Outcome::done(Vec::new()),
            ..Asked::default()
        };
        for mut request in requests {
            confirm_feed(&mut request, answered(SOURCE));
            let request = match request {
                Request::SetSettings { changes } => {
                    match self.web_edit(changes, ask.pump_edit.clone(), ask.alarm_edit.clone()) {
                        Ok(edit) => edit,
                        Err(asked) => return (*asked, None),
                    }
                }
                Request::SetOverride { fan, settings, .. } => Request::SetOverride {
                    fan,
                    settings,
                    confirmed: answered(OVERRIDE),
                },
                Request::SwitchProfile {
                    profile,
                    alarm_now,
                    put_back,
                } => Request::SwitchProfile {
                    profile,
                    alarm_now: alarm_now || answered(PROFILE),
                    put_back,
                },
                Request::SwitchGlobalProfile { profile, again, .. } => {
                    let ask = !answered(PROFILE);
                    Request::SwitchGlobalProfile {
                        profile,
                        again,
                        ask,
                    }
                }
                other => other,
            };
            let mut outcome = self.handle(request, super::lend(&mut port), now);
            outcome.reply.retain(|event| match event {
                Event::ProfileAlarms { profile, risks } => {
                    asked.question.clone_from(risks);
                    asked.switches = Some(*profile);
                    false
                }
                _ => true,
            });
            asked.outcome.broadcast.append(&mut outcome.broadcast);
            asked.outcome.reply = outcome.reply;
            if !asked.outcome.reply.contains(&Event::Done) {
                break;
            }
        }
        (asked, back)
    }
}
