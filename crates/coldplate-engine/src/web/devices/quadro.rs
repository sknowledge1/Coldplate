use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::{NameChange, made_curve, preview};
use coldplate_ipc::{Event, Request, SettingChange, curve, hex, is_pump};
use coldplate_proto::quadro::{
    CurvePoint, Fan, NameSlot, Names, Setting, Settings, SoftwareSensor, TemperatureSensor,
};
use serde_json::{Value, json};

use super::super::view::flow_view;
use super::{Check, Edit, Modes, not_here};
use crate::session::Ask;

const NO_SOURCE: i32 = 0xFFFF;

#[derive(Default)]
pub struct Held {
    pub settings: Option<Settings>,
    pub names: Option<Names>,
}

fn fan_of(number: u8) -> Result<Fan, String> {
    Fan::from_number(usize::from(number)).ok_or_else(|| trf("There is no fan {0}.", &[&number]))
}

fn change((setting, value): (Setting, i32)) -> SettingChange {
    SettingChange {
        name: setting.to_string(),
        value,
    }
}

fn curve_of(settings: &Settings, fan: Fan) -> Vec<(i32, i32)> {
    let at = |point| {
        let get = |setting| settings.get(setting);
        (
            get(Setting::CurveTemperature(fan, point)),
            get(Setting::CurvePower(fan, point)),
        )
    };
    CurvePoint::all().map(at).collect()
}

fn curve_changes(fan: Fan, now: &[(i32, i32)], wanted: &[(i32, i32)]) -> Vec<SettingChange> {
    let mut changes = Vec::new();
    for ((point, was), is) in CurvePoint::all().zip(now).zip(wanted) {
        if was.0 != is.0 {
            changes.push(change((Setting::CurveTemperature(fan, point), is.0)));
        }
        if was.1 != is.1 {
            changes.push(change((Setting::CurvePower(fan, point), is.1)));
        }
    }
    changes
}

fn only_raises(before: &Settings, changed: &SettingChange) -> bool {
    match changed.name.parse() {
        Ok(setting @ Setting::PowerPreset(fan)) => {
            before.get(Setting::Mode(fan)) == 0 && changed.value >= before.get(setting)
        }
        Ok(setting @ Setting::Mode(_)) => changed.value == before.get(setting),
        _ => false,
    }
}

impl Held {
    pub fn take(&mut self, event: &Event) -> Result<(), String> {
        let unknown = |_| tr("Coldplate does not recognise these QUADRO settings.");
        let bytes = |report: &str| hex::decode(report).unwrap_or_default();
        match event {
            Event::QuadroSettings { report, .. } => {
                let report = bytes(report.as_ref().map_err(Clone::clone)?);
                self.settings = Some(Settings::from_report(&report).map_err(unknown)?);
            }
            Event::QuadroNames { report, .. } => {
                let report = bytes(report.as_ref().map_err(Clone::clone)?);
                self.names = Some(Names::from_report(&report).map_err(|error| error.to_string())?);
            }
            _ => {}
        }
        Ok(())
    }

    pub fn modes(&self) -> Modes {
        let mode = |index| Some(self.settings.as_ref()?.get(Setting::Mode(Fan::new(index)?)));
        std::array::from_fn(mode)
    }

    fn settings(&self) -> Result<&Settings, String> {
        self.settings.as_ref().ok_or_else(not_here)
    }

    fn name(&self, slot: NameSlot) -> String {
        let own = self.names.as_ref().map(|names| names.get(slot));
        own.filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| match slot {
                NameSlot::Fan(fan) => trf("Fan {0}", &[&fan.number()]),
                NameSlot::TemperatureSensor(sensor) => {
                    trf("Temperature input {0}", &[&sensor.number()])
                }
                NameSlot::SoftwareSensor(sensor) => trf("Software sensor {0}", &[&sensor.number()]),
                _ => tr("Flow"),
            })
    }

    pub fn edit(&self, ask: &Ask) -> Result<Edit, String> {
        let settings = self.settings()?;
        let changes = match ask {
            Ask::Fan { fan, key, value } => {
                let name = format!("fan{}.{key}", fan_of(*fan)?.number());
                let setting: Setting = name.parse().map_err(|_| not_here())?;
                vec![change((setting, *value))]
            }
            Ask::Hold { fan, power, .. } => {
                let fan = fan_of(*fan)?;
                vec![
                    change((Setting::PowerPreset(fan), *power)),
                    change((Setting::Mode(fan), 0)),
                ]
            }
            Ask::Source { fan, mode, source } => {
                let fan = fan_of(*fan)?;
                vec![
                    change((Setting::Source(fan), *source)),
                    change((Setting::Mode(fan), *mode)),
                ]
            }
            Ask::CurvePoint {
                fan,
                point,
                temperature,
                power,
            } => {
                let fan = fan_of(*fan)?;
                let now = curve_of(settings, fan);
                let index = usize::from(*point);
                if index >= now.len() {
                    return Err(tr("The curve has no such point."));
                }
                let temperature = (*temperature).clamp(curve::LOWEST, curve::HIGHEST);
                let moved =
                    curve::with_point(&now, index, (temperature, (*power).clamp(0, 10_000)));
                curve_changes(fan, &now, &moved)
            }
            Ask::Curve { fan, points } => {
                let fan = fan_of(*fan)?;
                let now = curve_of(settings, fan);
                let rises = points.windows(2).all(|pair| pair[0].0 <= pair[1].0);
                if points.len() != now.len() || !rises {
                    return Err(tr("The curve ends below where it begins."));
                }
                curve_changes(fan, &now, points)
            }
            Ask::MakeCurve {
                fan,
                from,
                to,
                low,
                high,
                shape,
            } => made_curve(fan_of(*fan)?, *from, *to, *low, *high, *shape)?
                .into_iter()
                .map(change)
                .collect(),
            Ask::Set { name, value, .. } => match name.parse() {
                Ok(
                    setting @ (Setting::TemperatureOffset(_)
                    | Setting::FlowPulsesPerLitre
                    | Setting::FlowCorrection),
                ) => vec![change((setting, *value))],
                _ => return Err(not_here()),
            },
            Ask::Name { slot, name } => {
                return Ok(Edit::Name(NameChange {
                    slot: slot.clone(),
                    name: name.trim().to_owned(),
                }));
            }
            _ => return Err(not_here()),
        };
        Ok(Edit::Settings(changes))
    }

    pub fn checks(&self, edit: &Edit) -> Result<Vec<Check>, String> {
        let Edit::Settings(changes) = edit else {
            return Ok(Vec::new());
        };
        let before = self.settings()?;
        let shown = preview(before, changes)?;
        let slower = !changes.iter().all(|change| only_raises(before, change));
        let mut checks = Vec::new();
        for fan in Fan::all() {
            let name = self.name(NameSlot::Fan(fan));
            let affected = shown.outputs.contains(&fan);
            let low = shown.low && affected || shown.source_risks.contains(&fan);
            let pump = is_pump(None, &name);
            if pump && low {
                // i18n: a question on the web page; {0} is the name of a pump output
                let line = trf(
                    "{0} could stop or run below 20 %. Check that the pump will keep running.",
                    &[&name],
                );
                checks.push(Check::now(line));
            } else if pump && affected && slower {
                // i18n: a question on the web page; {0} is the name of an output
                let line = trf(
                    "This change affects {0}. Check that the pump will keep running.",
                    &[&name],
                );
                checks.push(Check::now(line));
            } else if low {
                // i18n: a question on the web page; {0} is the name of an output
                let line = trf(
                    "{0} could stop or run below 20 %. Make sure that no pump is connected to it.",
                    &[&name],
                );
                checks.push(Check::once(format!("fan{}", fan.number()), line));
            }
        }
        if shown.low && checks.is_empty() {
            checks.push(Check::now(tr(
                "These changes could stop a pump or run it below 20 %. Check the affected outputs.",
            )));
        }
        Ok(checks)
    }

    pub fn request(&self, edit: &Edit, serial: String, read: u32, query: u32) -> Option<Request> {
        Some(match edit {
            Edit::Settings(changes) => Request::ApplyQuadroSettings {
                serial,
                read,
                query,
                allow_low: preview(self.settings.as_ref()?, changes).is_ok_and(|shown| shown.low),
                changes: changes.clone(),
                aquabus_review: None,
            },
            Edit::Name(change) => Request::ApplyQuadroNames {
                serial,
                read,
                query,
                changes: vec![change.clone()],
            },
            _ => return None,
        })
    }

    pub fn back(&self, edit: &Edit) -> Option<Edit> {
        match edit {
            Edit::Settings(changes) => {
                let settings = self.settings.as_ref()?;
                let before = |changed: &SettingChange| {
                    let setting: Setting = changed.name.parse().ok()?;
                    Some(change((setting, settings.get(setting))))
                };
                Some(Edit::Settings(
                    changes.iter().map(before).collect::<Option<_>>()?,
                ))
            }
            Edit::Name(changed) => Some(Edit::Name(NameChange {
                name: self.names.as_ref()?.get(changed.slot.parse().ok()?),
                slot: changed.slot.clone(),
            })),
            _ => None,
        }
    }

    fn source_name(&self, raw: i32) -> String {
        let index = usize::try_from(raw).unwrap_or(usize::MAX);
        let slot = match index {
            0..=3 => TemperatureSensor::new(index).map(NameSlot::TemperatureSensor),
            4 => Some(NameSlot::Flow),
            5..=20 => SoftwareSensor::new(index - 5).map(NameSlot::SoftwareSensor),
            _ => None,
        };
        match slot {
            Some(slot) => self.name(slot),
            None if raw == NO_SOURCE => tr("No source"),
            None => trf("Source {0}", &[&raw]),
        }
    }

    pub fn view(&self, has: &dyn Fn(&str) -> bool) -> Value {
        let Some(settings) = &self.settings else {
            return json!({ "fans": [] });
        };
        let get = |setting: Setting| settings.get(setting);
        let slot_of = |raw: i32| match raw {
            0..=3 => Some(format!("temp{}", raw + 1)),
            4 => Some("flow1".to_owned()),
            5..=20 => Some(format!("soft{}", raw - 4)),
            _ => None,
        };
        let used = |raw: i32| Fan::all().any(|fan| get(Setting::Source(fan)) == raw);
        let sources: Vec<Value> = (0..=20)
            .filter(|&raw| {
                let live = slot_of(raw).is_some_and(|slot| has(&slot));
                raw < 4 || used(raw) || ((5..=12).contains(&raw) && live)
            })
            .map(|raw| json!({ "raw": raw, "name": self.source_name(raw), "read": slot_of(raw) }))
            .collect();
        let fans: Vec<Value> = Fan::all()
            .map(|fan| {
                let name = self.name(NameSlot::Fan(fan));
                let source = get(Setting::Source(fan));
                let mode = get(Setting::Mode(fan));
                let (least, fallback) = (
                    get(Setting::MinimumPower(fan)),
                    get(Setting::FallbackPower(fan)),
                );
                let holds = get(Setting::HoldMinimumPower(fan)) != 0;
                let can_stop = match mode {
                    0 => get(Setting::PowerPreset(fan)) == 0,
                    1 | 2 => !holds || least == 0 || fallback == 0,
                    _ => false,
                };
                json!({
                    "name": name,
                    "own_name": self.names.as_ref().map(|names| names.get(NameSlot::Fan(fan))),
                    "read": format!("fan{}", fan.number()),
                    "mode": mode,
                    "power": get(Setting::PowerPreset(fan)),
                    "source": source,
                    "source_name": self.source_name(source),
                    "source_read": slot_of(source),
                    "source_unfed": false,
                    "target": get(Setting::TargetTemperature(fan)),
                    "p": get(Setting::FactorP(fan)),
                    "i": get(Setting::FactorI(fan)),
                    "d": get(Setting::FactorD(fan)),
                    "reset_time": get(Setting::ResetTime(fan)),
                    "hysteresis": get(Setting::Hysteresis(fan)),
                    "startup": get(Setting::StartupTemperature(fan)),
                    "hold_min": holds,
                    "start_boost": get(Setting::StartBoost(fan)) != 0,
                    "pump": is_pump(None, &name),
                    "can_stop": can_stop,
                    "min_power": least,
                    "max_power": get(Setting::MaximumPower(fan)),
                    "fallback": fallback,
                    "chart_max": get(Setting::ChartMaximumSpeed(fan)),
                    "speed_choice": 5,
                    "modes": 4,
                    "curve": curve_of(settings, fan),
                })
            })
            .collect();
        let named = |slot: NameSlot, read: String, offset: Option<i32>| {
            json!({
                "slot": slot.to_string(),
                "read": read,
                "name": self.name(slot),
                "offset": offset,
            })
        };
        let mut sensors: Vec<Value> = TemperatureSensor::all()
            .map(|sensor| {
                let offset = Some(get(Setting::TemperatureOffset(sensor)));
                let read = format!("temp{}", sensor.number());
                named(NameSlot::TemperatureSensor(sensor), read, offset)
            })
            .collect();
        sensors.push(named(NameSlot::Flow, "flow1".to_owned(), None));
        for sensor in SoftwareSensor::all() {
            let read = format!("soft{}", sensor.number());
            if has(&read) {
                sensors.push(named(NameSlot::SoftwareSensor(sensor), read, None));
            }
        }
        json!({
            "fans": fans,
            "sources": sources,
            "sensors": sensors,
            "names": true,
            "flow": flow_view(
                get(Setting::FlowPulsesPerLitre),
                get(Setting::FlowCorrection),
            ),
        })
    }
}
