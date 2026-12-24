use coldplate_ipc::aquastream_xt::Edit as XtEdit;
use coldplate_ipc::d5next::source::LOWEST_FLOW_WITHOUT_A_SENSOR;
use coldplate_ipc::d5next::{self, Calibration, FanEdit, PumpEdit, Snapshot, lowest_cause};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, Request, SettingChange, curve, hex};
use coldplate_proto::aquastream_xt::{self, fan_power_percent};
use coldplate_proto::d5next::{Channel, FanField, Mode, Settings};
use coldplate_proto::octo::CurvePoint;
use serde_json::{Value, json};

use super::{Check, Edit, Modes, not_here};
use crate::session::Ask;

#[derive(Default)]
pub struct D5Next(pub Option<Box<Snapshot>>);

fn channel_of(fan: u8) -> Result<Channel, String> {
    match fan {
        1 => Ok(Channel::Pump),
        2 => Ok(Channel::Fan),
        _ => Err(trf("There is no fan {0}.", &[&fan])),
    }
}

fn change((field, value): (FanField, i32)) -> SettingChange {
    SettingChange {
        name: field.name(),
        value,
    }
}

fn curve_of(settings: &Settings, channel: Channel) -> Vec<(i32, i32)> {
    let at = |point| {
        let get = |field: FanField| field.get_on(channel, settings);
        (
            get(FanField::Temperature(point)),
            get(FanField::Output(point)),
        )
    };
    CurvePoint::all().map(at).collect()
}

fn curve_changes(now: &[(i32, i32)], wanted: &[(i32, i32)]) -> Vec<SettingChange> {
    let mut changes = Vec::new();
    for ((point, was), is) in CurvePoint::all().zip(now).zip(wanted) {
        if was.0 != is.0 {
            changes.push(change((FanField::Temperature(point), is.0)));
        }
        if was.1 != is.1 {
            changes.push(change((FanField::Output(point), is.1)));
        }
    }
    changes
}

fn only_raises(before: &Settings, changed: &SettingChange) -> bool {
    let Ok(field) = FanField::named_on(Channel::Pump, &changed.name) else {
        return false;
    };
    let was = field.get_on(Channel::Pump, before);
    match field {
        FanField::Power
        | FanField::Minimum
        | FanField::Maximum
        | FanField::Fallback
        | FanField::Output(_) => changed.value >= was,
        FanField::Target | FanField::Startup | FanField::Temperature(_) => changed.value <= was,
        FanField::ChartMaximum => true,
        FanField::Mode
        | FanField::StartBoost
        | FanField::HoldMinimum
        | FanField::Flow
        | FanField::FactorP
        | FanField::FactorI
        | FanField::FactorD
        | FanField::ResetTime
        | FanField::Hysteresis => changed.value == was,
    }
}

impl D5Next {
    pub fn take(&mut self, event: &Event) -> Result<(), String> {
        if let Event::D5NextSettings { result, .. } = event {
            let snapshot = result.as_ref().map_err(Clone::clone)?;
            if snapshot.current().is_none() {
                return Err(tr("Read the D5 NEXT settings again."));
            }
            self.0 = Some(snapshot.clone());
        }
        Ok(())
    }

    pub fn modes(&self) -> Modes {
        let mut modes = Modes::default();
        if let Ok(settings) = self.settings() {
            for (mode, channel) in modes.iter_mut().zip([Channel::Pump, Channel::Fan]) {
                *mode = Some(FanField::Mode.get_on(channel, &settings));
            }
        }
        modes
    }

    fn settings(&self) -> Result<Settings, String> {
        let current = self.0.as_ref().and_then(|snapshot| snapshot.current());
        current.ok_or_else(|| tr("Read the D5 NEXT settings again."))
    }

    pub fn edit(&self, ask: &Ask) -> Result<Edit, String> {
        let settings = self.settings()?;
        let (fan, changes) = match ask {
            Ask::Fan { fan, key, value } => {
                let field = FanField::named_on(channel_of(*fan)?, key)?;
                (fan, vec![change((field, *value))])
            }
            Ask::Hold { fan, power, .. } => {
                let held = [(FanField::Power, *power), (FanField::Mode, 0)];
                (fan, held.map(change).to_vec())
            }
            Ask::CurvePoint {
                fan,
                point,
                temperature,
                power,
            } => {
                let now = curve_of(&settings, channel_of(*fan)?);
                let index = usize::from(*point);
                if index >= now.len() {
                    return Err(tr("The curve has no such point."));
                }
                let temperature = (*temperature).clamp(curve::LOWEST, curve::HIGHEST);
                let moved =
                    curve::with_point(&now, index, (temperature, (*power).clamp(0, 10_000)));
                (fan, curve_changes(&now, &moved))
            }
            Ask::Curve { fan, points } => {
                let now = curve_of(&settings, channel_of(*fan)?);
                let rises = points.windows(2).all(|pair| pair[0].0 <= pair[1].0);
                if points.len() != now.len() || !rises {
                    return Err(tr("The curve ends below where it begins."));
                }
                (fan, curve_changes(&now, points))
            }
            Ask::MakeCurve {
                fan,
                from,
                to,
                low,
                high,
                shape,
            } => {
                let limits = curve::LOWEST..=curve::HIGHEST;
                if !limits.contains(from) || !limits.contains(to) || to - from < 100 {
                    return Err(tr("The curve ends below where it begins."));
                }
                let powers = [*low, *high].map(|power| power.clamp(0, 10_000));
                let (points, startup) = curve::automatic(*from, *to, powers[0], powers[1], *shape);
                let now = curve_of(&settings, channel_of(*fan)?);
                let mut changes = curve_changes(&now, &points);
                changes.push(change((FanField::Startup, startup)));
                (fan, changes)
            }
            Ask::Set { name, value, .. } if name == "sensor1.offset" => {
                let offset = i16::try_from(*value).map_err(|_| not_here())?;
                return Ok(Edit::Offset(offset));
            }
            _ => return Err(not_here()),
        };
        Ok(Edit::Output(channel_of(*fan)?, changes))
    }

    pub fn checks(&self, edit: &Edit) -> Result<Vec<Check>, String> {
        let snapshot = self.0.as_ref().ok_or_else(not_here)?;
        match edit {
            Edit::Offset(offset) => {
                let after = snapshot.calibrated(*offset)?;
                let before = self.settings()?;
                let colder = *offset < before.coolant_correction_centidegrees();
                let pump = before.control(Channel::Pump);
                let follows = matches!(pump.mode, Mode::TargetTemperature | Mode::Curve)
                    && pump.source.0 == 0;
                if colder && follows {
                    Self::pump_checks(&after)
                } else {
                    Ok(Vec::new())
                }
            }
            Edit::Output(Channel::Fan, changes) => {
                snapshot.fan(changes)?;
                Ok(vec![Check::once(
                    "fan",
                    tr(
                        "Make sure that only a fan is connected to the fan output. There must be no pump or flow sensor on it.",
                    ),
                )])
            }
            Edit::Output(Channel::Pump, changes) => {
                let after = snapshot.pump(changes)?;
                let before = self.settings()?;
                if changes.iter().all(|change| only_raises(&before, change)) {
                    return Ok(Vec::new());
                }
                Self::pump_checks(&after)
            }
            _ => Err(not_here()),
        }
    }

    fn pump_checks(after: &Settings) -> Result<Vec<Check>, String> {
        let lowest = after.lowest_output(Channel::Pump).ok_or_else(not_here)?;
        let power = lowest.centipercent / 100;
        let cause = lowest_cause(lowest.cause);
        // i18n: a question on the web page; {0} is a number of percent, {1} what sets it, such as fallback power
        let line = trf(
            "The pump could then run as low as {0} % ({1}). Check that this is safe for the loop.",
            &[&power, &cause],
        );
        let mut checks = vec![Check::now(line)];
        if lowest.can_stop {
            checks.push(Check::now(tr(
                "A controller can also give the pump 0 %, and the pump could stop.",
            )));
        }
        Ok(checks)
    }

    pub fn request(edit: &Edit, serial: String, read: u32, query: u32) -> Option<Request> {
        let edit = match edit {
            Edit::Offset(offset) => d5next::Edit::Calibration(Calibration {
                read,
                offset: *offset,
            }),
            Edit::Output(Channel::Fan, changes) => d5next::Edit::Fan(FanEdit {
                read,
                changes: changes.clone(),
                confirm_fan: true,
            }),
            Edit::Output(Channel::Pump, changes) => d5next::Edit::Pump(PumpEdit {
                read,
                changes: changes.clone(),
                confirm_pump: true,
            }),
            _ => return None,
        };
        Some(edit.request(serial, query))
    }

    pub fn back(&self, edit: &Edit) -> Option<Edit> {
        let settings = self.settings().ok()?;
        match edit {
            Edit::Offset(_) => Some(Edit::Offset(settings.coolant_correction_centidegrees())),
            Edit::Output(channel, changes) => {
                let before = |changed: &SettingChange| {
                    let field = FanField::named_on(*channel, &changed.name).ok()?;
                    Some(change((field, field.get_on(*channel, &settings))))
                };
                let changes = changes.iter().map(before).collect::<Option<_>>()?;
                Some(Edit::Output(*channel, changes))
            }
            _ => None,
        }
    }

    pub fn view(&self) -> Value {
        let Ok(settings) = self.settings() else {
            return json!({ "fans": [] });
        };
        let fan = |channel: Channel, name: String, read: &str| {
            let get = |field: FanField| field.get_on(channel, &settings);
            let control = settings.control(channel);
            let source = control.source.0;
            let can_stop = settings
                .lowest_output(channel)
                .is_some_and(|low| low.can_stop || low.centipercent == 0);
            json!({
                "name": name,
                "read": read,
                "mode": get(FanField::Mode),
                "power": get(FanField::Power),
                "source": source,
                "source_name": match source {
                    0 => tr("Coolant temperature"),
                    number @ 1..=8 => trf("Software sensor {0}", &[&number]),
                    _ => tr("No source"),
                },
                "source_read": match source {
                    0 => Some("coolant".to_owned()),
                    number @ 1..=8 => Some(format!("soft{number}")),
                    _ => None,
                },
                "source_unfed": false,
                "target": get(FanField::Target),
                "flow": control.flow_decilitres,
                "flow_floor": settings
                    .measures_flow_without_a_sensor()
                    .then_some(LOWEST_FLOW_WITHOUT_A_SENSOR),
                "startup": get(FanField::Startup),
                "pump": channel == Channel::Pump,
                "can_stop": can_stop,
                "min_power": get(FanField::Minimum),
                "max_power": get(FanField::Maximum),
                "fallback": get(FanField::Fallback),
                "chart_max": if channel == Channel::Pump { 5000 } else { 2000 },
                "curve": curve_of(&settings, channel),
                "modes": if channel.has_flow() { 4 } else { 3 },
            })
        };
        json!({
            "fans": [
                fan(Channel::Pump, tr("Pump"), "pump"),
                fan(Channel::Fan, tr("Fan"), "fan"),
            ],
            "sensors": [{
                "slot": "sensor1",
                "read": "coolant",
                "name": tr("Coolant temperature"),
                "offset": settings.coolant_correction_centidegrees(),
            }],
        })
    }
}

#[derive(Default)]
pub struct Xt(pub Option<(aquastream_xt::Settings, Option<u8>)>);

impl Xt {
    pub fn take(&mut self, event: &Event) -> Result<(), String> {
        if let Event::AquastreamXtSettings { report, undo, .. } = event {
            let report = hex::decode(report.as_ref().map_err(Clone::clone)?).unwrap_or_default();
            let settings =
                aquastream_xt::Settings::parse(&report).map_err(|error| error.to_string())?;
            self.0 = Some((settings, *undo));
        }
        Ok(())
    }

    pub fn can_go_back(&self, wrote: &Edit, to: u8) -> bool {
        let (Some((settings, undo)), Edit::FanPower(percent)) = (&self.0, wrote) else {
            return false;
        };
        *undo == Some(to)
            && aquastream_xt::fan_power_byte(*percent)
                .is_ok_and(|byte| byte == settings.fan_power_byte())
    }

    pub fn edit(&self, ask: &Ask) -> Result<Edit, String> {
        match ask {
            Ask::Fan { fan: 1, key, value } if key == "power" => {
                let percent = (*value).clamp(0, 10_000) / 100;
                Ok(Edit::FanPower(u8::try_from(percent).unwrap_or(100)))
            }
            _ => Err(not_here()),
        }
    }

    pub fn checks(&self, edit: &Edit) -> Result<Vec<Check>, String> {
        let (settings, _) = self.0.as_ref().ok_or_else(not_here)?;
        if let Edit::FanPower(percent) = edit {
            aquastream_xt::fan_power_byte(*percent)
                .and_then(|byte| settings.with_fan_power(byte))
                .map_err(|error| error.to_string())?;
        }
        Ok(vec![Check::once(
            "fan",
            tr("The fan output could then run slower. Check what it drives first."),
        )])
    }

    pub fn request(edit: &Edit, serial: String, read: u32, query: u32) -> Option<Request> {
        let edit = match edit {
            Edit::FanPower(percent) => XtEdit::FanPower {
                read,
                percent: *percent,
            },
            Edit::FanPowerBack(_) => XtEdit::Undo { read },
            _ => return None,
        };
        Some(Request::AquastreamXtSettings {
            serial,
            query,
            edit: Some(edit),
        })
    }

    pub fn back(&self, edit: &Edit) -> Option<Edit> {
        let (settings, _) = self.0.as_ref()?;
        matches!(edit, Edit::FanPower(_)).then(|| Edit::FanPowerBack(settings.fan_power_byte()))
    }

    pub fn view(&self) -> Value {
        let Some((settings, _)) = &self.0 else {
            return json!({ "fans": [] });
        };
        let power = i32::from(fan_power_percent(settings.fan_power_byte())) * 100;
        let locked = (!settings.fan_manual()).then(|| {
            tr("The pump controls this fan itself. Coldplate changes its power only while its mode is manual.")
        });
        json!({
            "fans": [{
                "name": tr("Fan"),
                "read": "fan",
                "pump": false,
                "mode": if settings.fan_manual() { json!(0) } else { Value::Null },
                "locked": locked,
                "power": power,
                "chart_max": 2000,
            }],
        })
    }
}
