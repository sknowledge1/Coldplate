use coldplate_ipc::aquaero::{
    AssignmentChange, AssignmentEdit, Control, ControllerChange, ControllerEdit, Controllers,
    Names, Output, PointChange, PointEdit, PointField, PresetChange, PresetEdit,
    SharedAssignmentChange, SharedAssignmentEdit, SharedPointChange, SharedPointEdit,
    SharedPresetChange, SharedPresetEdit, SharedTargetChange, SharedTargetEdit, Snapshot,
    TargetChange, TargetEdit, control_id, control_key, source_slot,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, Request};
use coldplate_proto::aquaero::{
    AQUABUS_FAN_COUNT, CONTROLLER_PRESET, OUTPUT_COUNT, TARGET_MAX, TARGET_MIN, is_preset,
};
use serde_json::{Value, json};

use super::{Check, Edit, not_here};
use crate::session::Ask;

const PRESETS: u16 = 32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Assignment(AssignmentChange),
    SharedAssignment(SharedAssignmentChange),
    Controller(ControllerChange),
    Preset(PresetChange),
    SharedPreset(SharedPresetChange),
    Target(TargetChange),
    SharedTarget(SharedTargetChange),
    Point(PointField, PointChange),
    SharedPoint(PointField, SharedPointChange),
}

type Group = ([bool; OUTPUT_COUNT], [bool; AQUABUS_FAN_COUNT]);

fn one(fan: u8) -> Group {
    let fan = usize::from(fan);
    (
        std::array::from_fn(|index| index + 1 == fan),
        std::array::from_fn(|index| index + OUTPUT_COUNT + 1 == fan),
    )
}

impl Change {
    fn reaches(self) -> Group {
        match self {
            Self::Assignment(change) => one(change.output),
            Self::SharedAssignment(change) => (change.outputs(), [false; AQUABUS_FAN_COUNT]),
            Self::Controller(change) => one(change.output),
            Self::Preset(change) => one(change.output),
            Self::SharedPreset(change) => (change.outputs, change.aquabus),
            Self::Target(change) => one(change.output),
            Self::SharedTarget(change) => (change.outputs, change.aquabus),
            Self::Point(_, change) => one(change.output),
            Self::SharedPoint(_, change) => (change.outputs, change.aquabus),
        }
    }

    fn check(self, snapshot: &Snapshot) -> Result<(), String> {
        match self {
            Self::Assignment(change) => snapshot.check_assignment_change(change),
            Self::SharedAssignment(change) => snapshot.check_shared_assignment_change(change),
            Self::Controller(change) => snapshot.check_controller_change(change),
            Self::Preset(change) => snapshot.check_preset_change(change),
            Self::SharedPreset(change) => snapshot.check_shared_preset_change(change),
            Self::Target(change) => snapshot.check_target_change(change),
            Self::SharedTarget(change) => snapshot.check_shared_target_change(change),
            Self::Point(PointField::Output, change) => snapshot.check_point_change(change),
            Self::Point(PointField::Temperature, change) => {
                snapshot.check_point_temperature_change(change)
            }
            Self::SharedPoint(field, change) => snapshot.check_shared_point_change(field, change),
        }
    }
}

#[derive(PartialEq)]
pub struct Stored {
    outputs: [Output; OUTPUT_COUNT],
    controllers: Option<Box<Controllers>>,
    revision: Option<u64>,
}

#[derive(Default)]
pub struct Held(pub Option<Box<Snapshot>>);

fn control_name(names: &Names, control: Control) -> String {
    let source_name = |raw| names.source(raw);
    let original = match control {
        Control::Preset { number, hundredths } => {
            let power = hundredths / 100;
            // i18n: a preset of an aquaero; {0} is its number, {1} its power in percent
            trf("Preset {0}: {1} %", &[&number, &power])
        }
        Control::Curve { number, source, .. } => {
            // i18n: a curve controller of an aquaero; {0} is its number, {1} the sensor it follows
            trf("Curve {0}: {1}", &[&number, &source_name(source)])
        }
        Control::Pid {
            number,
            source,
            target: Some(target),
        } => {
            let source = source_name(source);
            let target = format!("{:.1}", f64::from(target) / 100.0);
            // i18n: a controller of an aquaero; {0} is its number, {1} the sensor it follows, {2} the temperature to keep
            trf(
                "Controller {0}: {1} at {2} °C",
                &[&number, &source, &target],
            )
        }
        Control::Pid { number, source, .. } => {
            trf("Controller {0}: {1}", &[&number, &source_name(source)])
        }
        // i18n: a controller of an aquaero that switches at two temperatures; {0} is its number, {1} the sensor it follows
        Control::TwoPoint { number, source } => trf(
            "Two-point controller {0}: {1}",
            &[&number, &source_name(source)],
        ),
        Control::None => tr("No controller"),
        Control::Unknown(id) => trf("Unknown controller ({0})", &[&format!("{id:#06x}")]),
    };
    let own = control_key(control).and_then(|key| names.own(&key).map(str::to_owned));
    match own {
        Some(own) => format!("{own} · {original}"),
        None => original,
    }
}

fn group_names(names: &Names, (outputs, slots): Group, but: usize) -> Vec<String> {
    let local = (0..OUTPUT_COUNT)
        .filter(|&index| outputs[index] && index != but)
        .map(|index| names.fan(index + 1));
    let bus = (0..AQUABUS_FAN_COUNT)
        .filter(|&index| slots[index])
        .map(|index| names.fan(index + 5));
    local.chain(bus).collect()
}

fn drives_several(snapshot: &Snapshot, control: Control) -> bool {
    let local = snapshot.outputs.iter().filter(|o| o.control == control);
    local.count() > 1 || snapshot.aquabus_followers(control).contains(&true)
}

impl Held {
    pub fn stored(&self) -> Option<Stored> {
        self.0.as_deref().map(|snapshot| Stored {
            outputs: snapshot.outputs,
            controllers: snapshot.controllers.clone(),
            revision: snapshot.revision,
        })
    }

    pub fn take(&mut self, event: &Event) -> Result<(), String> {
        if let Event::AquaeroSettings { result, .. } = event {
            self.0 = Some(result.as_ref().map_err(Clone::clone)?.clone());
        }
        Ok(())
    }

    fn change(&self, ask: &Ask) -> Result<Change, String> {
        let snapshot = self.0.as_deref().ok_or_else(not_here)?;
        let bank = snapshot.controllers.as_deref().ok_or_else(not_here)?;
        let (Ask::Fan { fan, .. } | Ask::CurvePoint { fan, .. } | Ask::Controller { fan, .. }) =
            ask
        else {
            return Err(not_here());
        };
        let control = snapshot
            .fan_control(*fan)
            .ok_or_else(|| trf("There is no fan {0}.", &[fan]))?;
        if usize::from(*fan) > OUTPUT_COUNT && !matches!(ask, Ask::Controller { .. }) {
            return Err(not_here());
        }
        let several = drives_several(snapshot, control);
        Ok(match (ask, control) {
            (Ask::Fan { key, value, .. }, Control::Preset { number, .. }) if key == "power" => {
                let hundredths = u16::try_from(*value).map_err(|_| not_here())?;
                if several {
                    let (outputs, aquabus) = snapshot.shared_preset_group(number)?;
                    Change::SharedPreset(SharedPresetChange {
                        outputs,
                        preset: number,
                        hundredths,
                        aquabus,
                    })
                } else {
                    Change::Preset(PresetChange {
                        output: snapshot.preset_output(number)?,
                        preset: number,
                        hundredths,
                    })
                }
            }
            (Ask::Fan { key, value, .. }, Control::Pid { number, .. })
                if key == "target-temperature" =>
            {
                let hundredths = i16::try_from(*value).map_err(|_| not_here())?;
                if several {
                    let (outputs, aquabus) = snapshot.shared_target_group(number)?;
                    Change::SharedTarget(SharedTargetChange {
                        outputs,
                        pid: number,
                        hundredths,
                        aquabus,
                    })
                } else {
                    Change::Target(TargetChange {
                        output: snapshot.target_output(number)?,
                        pid: number,
                        hundredths,
                    })
                }
            }
            (
                Ask::CurvePoint {
                    point,
                    temperature,
                    power,
                    ..
                },
                Control::Curve { number, .. },
            ) => {
                let now = bank.curves[usize::from(number.saturating_sub(1)).min(3)]
                    .points
                    .get(usize::from(*point))
                    .ok_or_else(|| tr("The curve has no such point."))?;
                let (field, value) = if i32::from(now.power) != *power {
                    (PointField::Output, *power)
                } else {
                    (PointField::Temperature, *temperature)
                };
                let hundredths = u16::try_from(value).map_err(|_| not_here())?;
                let point = u16::from(*point) + 1;
                if several {
                    let (outputs, aquabus) = snapshot.shared_curve_group(number)?;
                    Change::SharedPoint(
                        field,
                        SharedPointChange {
                            outputs,
                            curve: number,
                            point,
                            hundredths,
                            aquabus,
                        },
                    )
                } else {
                    Change::Point(
                        field,
                        PointChange {
                            output: snapshot.curve_output(number)?,
                            curve: number,
                            point,
                            hundredths,
                        },
                    )
                }
            }
            (Ask::Controller { fan, to }, from) => Self::moved(snapshot, *fan, from, *to)?,
            _ => return Err(not_here()),
        })
    }

    fn moved(snapshot: &Snapshot, output: u8, from: Control, to: u16) -> Result<Change, String> {
        let Control::Preset { number, .. } = from else {
            let from = control_id(from);
            return Ok(Change::Controller(ControllerChange { output, from, to }));
        };
        if !is_preset(to) {
            let from = control_id(from);
            return Ok(Change::Controller(ControllerChange { output, from, to }));
        }
        let change = AssignmentChange {
            output,
            from: number,
            to: to - CONTROLLER_PRESET + 1,
        };
        if snapshot.check_assignment_change(change).is_ok() {
            return Ok(Change::Assignment(change));
        }
        snapshot
            .shared_assignment(output, change.to)
            .map(Change::SharedAssignment)
    }

    pub fn edit(&self, ask: &Ask) -> Result<Edit, String> {
        self.change(ask).map(Edit::Aquaero)
    }

    pub fn checks(&self, edit: &Edit) -> Result<Vec<Check>, String> {
        let (Edit::Aquaero(change), Some(snapshot)) = (edit, self.0.as_deref()) else {
            return Err(not_here());
        };
        change.check(snapshot)?;
        let (outputs, slots) = change.reaches();
        let mut checks = Vec::new();
        for number in (1..=OUTPUT_COUNT).filter(|number| outputs[number - 1]) {
            checks.push(Check::once(
                format!("fan{number}"),
                // i18n: a question on the web page; {0} is the number of an aquaero output
                trf(
                    "Make sure that only a fan is connected to output {0}, no pump. It may run slower after the change.",
                    &[&number],
                ),
            ));
        }
        for number in (5..5 + AQUABUS_FAN_COUNT).filter(|number| slots[number - 5]) {
            checks.push(Check::once(
                format!("fan{number}"),
                // i18n: a question on the web page; {0} is the number of a fan output of a device on the aquabus of an aquaero
                trf(
                    "Make sure that only a fan is connected as fan {0} on the aquabus, no pump. It may run slower after the change.",
                    &[&number],
                ),
            ));
        }
        Ok(checks)
    }

    pub fn request(edit: &Edit, serial: String, review: u32, query: u32) -> Option<Request> {
        let Edit::Aquaero(change) = *edit else {
            return None;
        };
        let (fan_only, fans_only, slots_checked) = (true, true, true);
        Some(match change {
            Change::Assignment(change) => Request::SetAquaeroAssignment {
                serial,
                query,
                edit: AssignmentEdit {
                    review,
                    change,
                    fan_only,
                },
            },
            Change::SharedAssignment(change) => Request::SetAquaeroSharedAssignment {
                serial,
                query,
                edit: SharedAssignmentEdit {
                    review,
                    change,
                    fans_only,
                },
            },
            Change::Controller(change) => Request::SetAquaeroController {
                serial,
                query,
                edit: ControllerEdit {
                    review,
                    change,
                    fan_only,
                },
            },
            Change::Preset(change) => Request::SetAquaeroPreset {
                serial,
                query,
                edit: PresetEdit {
                    review,
                    change,
                    fan_only,
                },
            },
            Change::SharedPreset(change) => Request::SetAquaeroSharedPreset {
                serial,
                query,
                edit: SharedPresetEdit {
                    review,
                    change,
                    fans_only,
                    slots_checked,
                },
            },
            Change::Target(change) => Request::SetAquaeroTarget {
                serial,
                query,
                edit: TargetEdit {
                    review,
                    change,
                    fan_only,
                },
            },
            Change::SharedTarget(change) => Request::SetAquaeroSharedTarget {
                serial,
                query,
                edit: SharedTargetEdit {
                    review,
                    change,
                    fans_only,
                    slots_checked,
                },
            },
            Change::Point(field, change) => {
                let edit = PointEdit {
                    review,
                    change,
                    fan_only,
                };
                match field {
                    PointField::Output => Request::SetAquaeroPoint {
                        serial,
                        query,
                        edit,
                    },
                    PointField::Temperature => Request::SetAquaeroPointTemperature {
                        serial,
                        query,
                        edit,
                    },
                }
            }
            Change::SharedPoint(field, change) => {
                let edit = SharedPointEdit {
                    review,
                    change,
                    fans_only,
                    slots_checked,
                };
                match field {
                    PointField::Output => Request::SetAquaeroSharedPoint {
                        serial,
                        query,
                        edit,
                    },
                    PointField::Temperature => Request::SetAquaeroSharedPointTemperature {
                        serial,
                        query,
                        edit,
                    },
                }
            }
        })
    }

    pub fn back(&self, edit: &Edit) -> Option<Edit> {
        let snapshot = self.0.as_deref()?;
        let bank = snapshot.controllers.as_deref()?;
        let at = |number: u16| usize::from(number).checked_sub(1);
        let point = |curve: u16, point: u16, field: PointField| {
            let held = bank.curves.get(at(curve)?)?.points.get(at(point)?)?;
            match field {
                PointField::Output => Some(held.power),
                PointField::Temperature => u16::try_from(held.temperature?).ok(),
            }
        };
        let Edit::Aquaero(change) = *edit else {
            return None;
        };
        Some(Edit::Aquaero(match change {
            Change::Assignment(change) => {
                let number = match snapshot.outputs.get(at(change.output.into())?)?.control {
                    Control::Preset { number, .. } => number,
                    _ => return None,
                };
                Change::Assignment(AssignmentChange {
                    from: change.to,
                    to: number,
                    ..change
                })
            }
            Change::SharedAssignment(change) => Change::SharedAssignment(change.inverse()),
            Change::Controller(change) => {
                snapshot.destination_source(change.from).ok()?;
                let control = snapshot.fan_control(change.output)?;
                Change::Controller(ControllerChange {
                    from: change.to,
                    to: control_id(control),
                    ..change
                })
            }
            Change::Preset(change) => Change::Preset(PresetChange {
                hundredths: *bank.presets.get(at(change.preset)?)?,
                ..change
            }),
            Change::SharedPreset(change) => Change::SharedPreset(SharedPresetChange {
                hundredths: *bank.presets.get(at(change.preset)?)?,
                ..change
            }),
            Change::Target(change) => Change::Target(TargetChange {
                hundredths: bank.targets.get(at(change.pid)?)?.target?,
                ..change
            }),
            Change::SharedTarget(change) => Change::SharedTarget(SharedTargetChange {
                hundredths: bank.targets.get(at(change.pid)?)?.target?,
                ..change
            }),
            Change::Point(field, change) => Change::Point(
                field,
                PointChange {
                    hundredths: point(change.curve, change.point, field)?,
                    ..change
                },
            ),
            Change::SharedPoint(field, change) => Change::SharedPoint(
                field,
                SharedPointChange {
                    hundredths: point(change.curve, change.point, field)?,
                    ..change
                },
            ),
        }))
    }

    fn choices(names: &Names, snapshot: &Snapshot, output: u8, control: Control) -> Vec<Value> {
        let mut choices = snapshot.controller_destinations(output);
        if matches!(control, Control::Preset { .. }) {
            choices.extend((0..PRESETS).filter_map(|index| {
                let to = CONTROLLER_PRESET + index;
                let change = Self::moved(snapshot, output, control, to).ok()?;
                change.check(snapshot).ok()?;
                Some((to, snapshot.control_for(to)?))
            }));
        }
        choices
            .into_iter()
            .map(|(raw, control)| json!({ "raw": raw, "name": control_name(names, control) }))
            .collect()
    }

    fn fan_view(names: &Names, snapshot: &Snapshot, index: usize) -> Value {
        let output = (index + 1) as u8;
        let control = snapshot.outputs[index].control;
        let bank = snapshot.controllers.as_deref();
        let several = drives_several(snapshot, control);
        let group = match control {
            Control::Preset { number, .. } if several => snapshot.shared_preset_group(number),
            Control::Preset { number, .. } => snapshot.preset_output(number).map(one),
            Control::Pid { number, .. } if several => snapshot.shared_target_group(number),
            Control::Pid { number, .. } => snapshot.target_output(number).map(one),
            Control::Curve { number, .. } if several => snapshot.shared_curve_group(number),
            Control::Curve { number, .. } => snapshot.curve_output(number).map(one),
            _ => Err(tr(
                "Coldplate only shows this controller. Choose another one to change this fan here.",
            )),
        };
        let (mode, source) = match control {
            Control::Preset { .. } => (Some(0), None),
            Control::Pid { source, .. } => (Some(1), Some(source)),
            Control::Curve { source, .. } => (Some(2), Some(source)),
            Control::TwoPoint { source, .. } => (None, Some(source)),
            _ => (None, None),
        };
        let mut view = json!({
            "name": names.fan(output),
            "read": format!("fan{output}"),
            "pump": false,
            "mode": mode,
            "source": source,
            "source_name": source.map(|raw| names.source(raw)),
            "source_read": source.and_then(source_slot),
            "source_note": source.and_then(|source| snapshot.source_note(source, |raw| {
                format!("{:.1} °C", f64::from(raw) / 100.0)
            })),
            "control": control_id(control),
            "control_name": control_name(names, control),
            "choices": Self::choices(names, snapshot, output, control),
            "shared": group.as_ref().map(|&group| group_names(names, group, index)).unwrap_or_default(),
            "locked": group.err(),
            "min_power": snapshot.outputs[index].min_power,
            "max_power": snapshot.outputs[index].max_power,
            "chart_max": 2000,
        });
        match control {
            Control::Preset { hundredths, .. } => view["power"] = json!(hundredths),
            Control::Pid { target, .. } => {
                view["target"] = json!(target);
                view["target_range"] = json!([TARGET_MIN, TARGET_MAX]);
            }
            Control::Curve { number, start, .. } => {
                let curve = bank.and_then(|bank| {
                    let points = bank.curves.get(usize::from(number).checked_sub(1)?)?.points;
                    let at = |point: coldplate_ipc::aquaero::Point| {
                        Some((point.temperature?, point.power))
                    };
                    points.into_iter().map(at).collect::<Option<Vec<_>>>()
                });
                if curve.is_none() {
                    view["mode"] = Value::Null;
                }
                view["curve"] = json!(curve);
                view["ranges"] = (1..=16)
                    .map(|point| {
                        let warmth = if several {
                            snapshot.shared_point_temperature_range(number, point)
                        } else {
                            snapshot.point_temperature_range(number, point)
                        };
                        json!([
                            warmth.ok(),
                            snapshot.point_power_range(number, point, several).ok()
                        ])
                    })
                    .collect();
                view["startup"] = json!(start);
            }
            _ => {}
        }
        view
    }

    fn bus_view(names: &Names, snapshot: &Snapshot, control: Control, number: usize) -> Value {
        let leader = snapshot
            .outputs
            .iter()
            .position(|output| control != Control::None && output.control == control);
        let locked = match leader {
            // i18n: on the web page, for a fan on the aquabus of an aquaero; {0} is the name of another fan
            Some(index) => trf(
                "This fan uses the same controller as {0}. Change it there.",
                &[&names.fan(index + 1)],
            ),
            None if control == Control::None => {
                tr("Coldplate cannot move this fan. Choose its controller on the aquaero.")
            }
            None => tr("Change this controller under Controllers in the Coldplate window."),
        };
        json!({
            "name": names.fan(number),
            "read": format!("fan{number}"),
            "number": number,
            "pump": false,
            "mode": null,
            "control": control_id(control),
            "control_name": control_name(names, control),
            "choices": Self::choices(names, snapshot, number as u8, control),
            "shared": [],
            "locked": locked,
        })
    }

    pub fn view(&self, has: &dyn Fn(&str) -> bool, names: &Names) -> Value {
        let Some(snapshot) = self.0.as_deref() else {
            return json!({ "fans": [] });
        };
        let own = (0..OUTPUT_COUNT).map(|index| Self::fan_view(names, snapshot, index));
        let bus = snapshot
            .controllers
            .as_deref()
            .and_then(|bank| bank.aquabus);
        let bus = (OUTPUT_COUNT + 1..)
            .zip(bus.into_iter().flatten())
            .filter(|(number, _)| has(&format!("fan{number}/speed")))
            .map(|(number, control)| Self::bus_view(names, snapshot, control, number));
        json!({ "fans": own.chain(bus).collect::<Vec<_>>() })
    }
}
