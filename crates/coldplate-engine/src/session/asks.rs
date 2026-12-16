use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::pumps::{Marks, Toggle};
use coldplate_ipc::{
    Deed, Event, FanOverride, Request, SettingChange, SpeedScaleAction, WebPage, is_pump,
};
use coldplate_proto::octo::{
    Fan, FanMode, NameSlot, Setting, alarms_raised_at_once, is_alarm_setting,
};
use serde::Deserialize;

use super::{Outcome, Port, Session};
use crate::{curve, fans};

const MOST_PROFILE_NAME: usize = 40;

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
    MakeCurve {
        fan: u8,
        from: i32,
        to: i32,
        low: i32,
        high: i32,
        shape: i32,
    },
    SpeedScale {
        key: String,
        action: SpeedScaleAction,
    },
    ControllerSpeed {
        fan: u8,
        speed: i32,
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
}

#[derive(Debug, Default, PartialEq)]
pub struct Asked {
    pub outcome: Outcome,
    pub point: Option<usize>,
    pub question: Vec<String>,
    pub switches: Option<u8>,
    pub unmark: Option<String>,
}

impl Asked {
    fn refused(message: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::failed(message),
            ..Self::default()
        }
    }
}

fn changes_of(changes: &[(Setting, i32)]) -> Request {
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
        if let Some(problem) = problem.as_ref().filter(|_| problem != self.web_shown.1) {
            // i18n: a line of the event log; {0} says what went wrong
            let line = trf("The web page cannot be served: {0}", &[problem]);
            self.events.note(&line);
        }
        self.web_shown = (addresses, problem);
        let event = self.web_event();
        if self.web_told.as_ref() == Some(&event) {
            return Vec::new();
        }
        self.web_told = Some(event.clone());
        vec![event]
    }

    pub(super) fn web_event(&self) -> Event {
        let web = self.config.service.web;
        Event::WebPage {
            on: web.on,
            port: web.port,
            addresses: self.web_shown.0.clone(),
            password: self.config.accounts.web_password.clone(),
            problem: self.web_shown.1.clone(),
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
        Ok(match setting {
            Setting::Mode(fan) if matches!(FanMode::try_from(value), Ok(FanMode::Follows(_))) => {
                let marks = self.config.pump_marks.get(&device.info.serial);
                let pump = |other: Fan| {
                    let mark = marks
                        .and_then(|marks| marks.get(&(other.number() as u8)))
                        .copied();
                    is_pump(mark, &device.names.get(NameSlot::Fan(other)))
                };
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

    fn sensor_change(&self, name: &str, value: i32, alarm_now: bool) -> Result<Request, Asked> {
        let setting = name.parse::<Setting>().ok().filter(|setting| {
            matches!(
                setting,
                Setting::TemperatureOffset(_)
                    | Setting::FlowPulsesPerLitre
                    | Setting::FlowCorrection
            )
        });
        let Some(setting) = setting else {
            return Err(Asked::refused(tr(
                "The web page does not change this setting.",
            )));
        };
        let Some(device) = self.device.as_ref() else {
            return Err(Asked::refused(tr("No device is connected.")));
        };
        if is_alarm_setting(setting) && !alarm_now {
            let mut after = device.settings.clone();
            if let Err(error) = after.set(setting, value) {
                return Err(Asked::refused(error.to_string()));
            }
            let risks = alarms_raised_at_once(&device.settings, &after, self.reading.0.as_ref());
            if !risks.is_empty() {
                return Err(Asked {
                    question: risks.iter().map(ToString::to_string).collect(),
                    ..Asked::default()
                });
            }
        }
        Ok(changes_of(&[(setting, value)]))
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

    fn request_for(&self, ask: Ask) -> Result<(Request, Option<usize>), Asked> {
        let plain = |request: Request| Ok((request, None));
        let refused = |message: String| Err(Asked::refused(message));
        match ask {
            Ask::Fan { fan, key, value } => Self::fan_asked(fan)
                .and_then(|fan| self.fan_changes(fan, &key, value))
                .or_else(refused),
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
                Ok((
                    changes_of(&fans::curve_changes(fan, &now, &moved)),
                    Some(at),
                ))
            }
            Ask::MakeCurve {
                fan,
                from,
                to,
                low,
                high,
                shape,
            } => match Self::fan_asked(fan) {
                Ok(_) if to < from => refused(tr("The curve ends below where it begins.")),
                Ok(fan) => plain(changes_of(&fans::made_curve(
                    fan, from, to, low, high, shape,
                ))),
                Err(message) => refused(message),
            },
            Ask::SpeedScale { key, action } => {
                if key.starts_with("octo/") {
                    plain(Request::SetSpeedScale { key, action })
                } else {
                    refused(tr("This speed reading is no longer available."))
                }
            }
            Ask::ControllerSpeed { fan, speed } => match Self::fan_asked(fan) {
                Ok(fan) => plain(changes_of(&fans::speed_changes(fan, speed))),
                Err(message) => refused(message),
            },
            Ask::Set {
                name,
                value,
                alarm_now,
            } => self
                .sensor_change(&name, value, alarm_now)
                .map(|request| (request, None)),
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
            }),
            Ask::SoftwareScale {
                sensor,
                scale,
                offset,
            } => plain(Request::SetSoftwareSensorScale {
                sensor,
                scale,
                offset,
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
                    Toggle::Ask(question) => Err(Asked {
                        question: question.lost().lines(&device.names),
                        unmark: Some(question.lost().key()),
                        ..Asked::default()
                    }),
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
            }),
            Ask::ResetOverride { fan } => plain(Request::SetOverride {
                fan,
                settings: FanOverride::default(),
            }),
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
            }),
            Ask::EditGlobal {
                profile,
                name,
                colour,
                device_profile,
            } => self
                .global_edit(profile, name, colour, device_profile)
                .map(|request| (request, None))
                .or_else(refused),
            Ask::KeepSettings | Ask::PutBack => match (&self.device, self.changed_notice()) {
                (Some(device), Some(notice)) => {
                    let serial = &device.info.serial;
                    let protocol = coldplate_ipc::PROTOCOL;
                    plain(if matches!(ask, Ask::KeepSettings) {
                        coldplate_ipc::octo::keep_settings(protocol, serial, notice)
                    } else {
                        coldplate_ipc::octo::put_profile_back(protocol, serial, notice, false)
                    })
                }
                _ => refused(tr("The OCTO has the settings of its profile.")),
            },
        }
    }

    pub fn asked(&mut self, ask: Ask, port: Option<&mut dyn Port>, now: Instant) -> Asked {
        let (request, point) = match self.request_for(ask) {
            Ok(found) => found,
            Err(asked) => return asked,
        };
        let mut outcome = self.handle(request, port, now);
        let mut asked = Asked {
            point,
            ..Asked::default()
        };
        outcome.reply.retain(|event| match event {
            Event::ProfileAlarms { profile, risks } => {
                asked.question.clone_from(risks);
                asked.switches = Some(*profile);
                false
            }
            _ => true,
        });
        asked.outcome = outcome;
        asked
    }
}
