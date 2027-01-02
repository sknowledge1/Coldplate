use std::collections::{BTreeMap, BTreeSet, VecDeque};

use coldplate_ipc::graph::{Input, Kind};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::values::{self, NO_VALUE, host_text, made_by_coldplate, measured_text};
use coldplate_ipc::{
    ChangedNotice, DeviceInfo, Event, FanOverride, GlobalProfiles, HostSensorInfo, InputValue,
    ProblemKind, Sample, SensorScaling, SpeedScale, Unit, hex, is_pump,
};
use coldplate_proto::octo::{
    Coolant, Fan, FlowSensorChoice, FlowSensorType, NameSlot, Names, Setting, Settings,
    SoftwareSensor, Status, TemperatureSensor,
};
use coldplate_proto::versions::OCTO_OVERRIDE_FROM;
use serde_json::{Value, json};

use super::devices::Devices;
use crate::{fans, guard, icons};

const HISTORY_LEN: usize = 600;
const SOURCE_NONE: i32 = 0xFFFF;

pub const TOPICS: [&str; 14] = [
    "hello",
    "service",
    "device",
    "sources",
    "scales",
    "fans",
    "sensors",
    "profiles",
    "global",
    "overrides",
    "inputs",
    "notice",
    "devices",
    "live",
];

#[derive(Default)]
pub struct Seen {
    version: String,
    pub(super) device: Option<DeviceInfo>,
    problem: Option<(String, ProblemKind)>,
    pub(super) settings: Option<Settings>,
    pub(super) names: Option<Names>,
    pub(super) status: Option<Status>,
    pub(super) time: u64,
    pub(super) host: Vec<HostSensorInfo>,
    pub(super) host_values: Vec<Option<i64>>,
    pub(super) fed_by: Vec<Option<String>>,
    scaling: Vec<SensorScaling>,
    scales: Vec<Option<SpeedScale>>,
    units: Vec<Option<Unit>>,
    saved: Vec<Option<u64>>,
    profile_matches: bool,
    replaced: Option<u8>,
    profile_names: Vec<String>,
    global: Option<(GlobalProfiles, u8)>,
    pub(super) profiles_running: bool,
    pub(super) maintenance: bool,
    pub(super) safe_mode: bool,
    boards: bool,
    overrides: Vec<FanOverride>,
    trim: f64,
    back: Vec<Option<i32>>,
    apart: Vec<bool>,
    inputs: Vec<InputValue>,
    inputs_running: bool,
    pub(super) marks: Vec<Option<bool>>,
    pub(super) notice: Option<ChangedNotice>,
    pub(super) subtractions: BTreeMap<String, [String; 2]>,
    pub(super) has_read: BTreeSet<String>,
    history: VecDeque<Moment>,
    pub(super) devices: Devices,
}

#[derive(Clone, Copy)]
struct Moment {
    time: u64,
    speeds: [u16; Fan::COUNT],
    outputs: [u16; Fan::COUNT],
    currents: [u16; Fan::COUNT],
    temperatures: [Option<i16>; TemperatureSensor::COUNT],
    flow: u16,
}

impl Moment {
    fn new(time: u64, status: &Status) -> Self {
        Self {
            time,
            speeds: status.fans.map(|fan| fan.rpm),
            outputs: status.fans.map(|fan| fan.power_centipercent),
            currents: status.fans.map(|fan| fan.current_milliamps),
            temperatures: status.temperatures.map(|value| value.map(|value| value.0)),
            flow: status.flow_decilitres_per_hour,
        }
    }

    fn view(&self) -> Value {
        json!([
            self.time,
            self.speeds,
            self.outputs,
            self.currents,
            self.temperatures,
            self.flow
        ])
    }
}

fn status_of(sample: &Sample) -> Option<Status> {
    let report = hex::decode(sample.report.as_ref()?)?;
    Status::parse(&report).ok()
}

impl Seen {
    pub fn take(&mut self, event: &Event) -> &'static [&'static str] {
        match event {
            Event::Hello { version, .. } => {
                self.version.clone_from(version);
                &["hello"]
            }
            Event::Device { device, .. } => {
                self.device.clone_from(device);
                if device.is_some() {
                    self.problem = None;
                } else {
                    self.settings = None;
                    self.scales.clear();
                    self.names = None;
                    self.status = None;
                    self.notice = None;
                }
                &[
                    "device",
                    "devices",
                    "scales",
                    "fans",
                    "sensors",
                    "profiles",
                    "overrides",
                    "notice",
                ]
            }
            Event::DeviceProblem { message, kind } => {
                self.problem = Some((message.clone(), *kind));
                &["device"]
            }
            Event::Settings { report } => {
                self.settings =
                    hex::decode(report).and_then(|bytes| Settings::from_report(&bytes).ok());
                &["scales", "fans", "sensors", "profiles", "overrides", "live"]
            }
            Event::SpeedScales { scales } => {
                self.scales = Fan::all()
                    .map(|fan| {
                        scales
                            .get(&format!("octo/fan{}/speed", fan.number()))
                            .cloned()
                    })
                    .collect();
                &["scales"]
            }
            Event::Names { report } => {
                self.names = hex::decode(report).and_then(|bytes| Names::from_report(&bytes).ok());
                &["fans", "sensors", "overrides", "notice"]
            }
            Event::Sample(sample) => {
                self.sample(sample);
                &["live"]
            }
            Event::History { samples } => {
                self.history.clear();
                for sample in samples {
                    self.sample(sample);
                }
                &["live"]
            }
            Event::HostSensors { sensors } => {
                let old = self.host.iter().map(|sensor| &sensor.id);
                if !old.eq(sensors.iter().map(|sensor| &sensor.id)) {
                    self.host_values.clear();
                }
                self.host.clone_from(sensors);
                &["sources", "fans", "sensors", "devices", "live"]
            }
            Event::SoftwareSensors {
                sources,
                scaling,
                units,
                ..
            } => {
                self.fed_by.clone_from(sources);
                self.scaling.clone_from(scaling);
                self.units.clone_from(units);
                &["fans", "sensors"]
            }
            Event::Profiles {
                saved,
                device_matches_active,
                names,
                replaced,
            } => {
                self.saved.clone_from(saved);
                self.profile_matches = *device_matches_active;
                self.replaced = replaced.as_ref().map(|replaced| replaced.profile);
                self.profile_names.clone_from(names);
                &["profiles"]
            }
            Event::GlobalProfiles {
                profiles, active, ..
            } => {
                self.global = Some((profiles.clone(), *active));
                &["global"]
            }
            Event::Overrides {
                overrides,
                trim,
                back,
                apart,
            } => {
                self.overrides.clone_from(overrides);
                self.trim = *trim;
                self.back.clone_from(back);
                self.apart.clone_from(apart);
                &["fans", "overrides"]
            }
            Event::Inputs { inputs } => {
                self.inputs.clone_from(inputs);
                &["inputs", "live"]
            }
            Event::Service { settings, .. } => {
                self.profiles_running = settings.running().profiles;
                self.inputs_running = settings.running().inputs;
                self.maintenance = settings.maintenance;
                self.safe_mode = settings.safe_mode;
                self.boards = settings.monitor.boards;
                &["hello", "service", "devices", "global", "inputs", "live"]
            }
            Event::PumpMarks { marks } => {
                self.marks.clone_from(marks);
                &["fans", "overrides"]
            }
            Event::DeviceChanged { notice } => {
                self.notice.clone_from(notice);
                &["notice"]
            }
            Event::VirtualSensors { sensors } => {
                self.subtractions = sensors
                    .iter()
                    .filter_map(|sensor| {
                        let graph = &sensor.graph;
                        let out = graph.blocks.iter().find(|block| block.kind == Kind::Out)?;
                        let input = |wire| match wire {
                            Input::From { from } => graph.block(from),
                            Input::Fixed(_) => None,
                        };
                        let result = input(out.input(0))?;
                        if result.kind != Kind::Subtract {
                            return None;
                        }
                        let source = |index| match &input(result.input(index))?.kind {
                            Kind::Source { value, .. } => Some(value.clone()),
                            _ => None,
                        };
                        Some((
                            format!("host/{}", sensor.host_id()),
                            [source(0)?, source(1)?],
                        ))
                    })
                    .collect();
                &[]
            }
            Event::HasRead { ids } => {
                self.has_read = ids.iter().cloned().collect();
                &[]
            }
            Event::Devices { devices } => {
                self.devices.seen(devices);
                &["devices"]
            }
            Event::AquaeroNames { names } => {
                self.devices.named(names);
                &["devices"]
            }
            event if self.devices.overheard(event) => &["devices"],
            _ => &[],
        }
    }

    fn sample(&mut self, sample: &Sample) {
        self.time = sample.time;
        self.status = status_of(sample);
        if let Some(status) = &mut self.status {
            values::settle_units(status, sample);
        }
        self.host_values.clone_from(&sample.host);
        if let Some(status) = &self.status {
            self.history.push_back(Moment::new(sample.time, status));
            while self.history.len() > HISTORY_LEN {
                self.history.pop_front();
            }
        }
    }

    fn serial(&self) -> Option<&str> {
        self.device.as_ref().map(|device| device.serial.as_str())
    }

    pub fn history(&self) -> Value {
        let samples: Vec<Value> = self.history.iter().map(Moment::view).collect();
        json!({ "samples": samples })
    }

    pub fn topic(&self, topic: &str) -> Value {
        match topic {
            "hello" => json!({
                "version": self.version,
                "page": *super::VERSION,
                "language": coldplate_ipc::i18n::language(),
            }),
            "service" => json!({ "maintenance": self.maintenance }),
            "device" => self.device_view(),
            "sources" => self.sources_view(),
            "scales" => self.scales_view(),
            "fans" => self.fans_view(),
            "sensors" => self.sensors_view(),
            "profiles" => self.profiles_view(),
            "global" => self.global_view(),
            "overrides" => self.overrides_view(),
            "inputs" => self.inputs_view(),
            "notice" => self.notice_view(),
            "devices" => self.devices.view(&self.host, self.serial(), self.boards),
            "live" => self.live_view(),
            _ => Value::Null,
        }
    }

    fn device_view(&self) -> Value {
        let problem = match (&self.device, &self.problem) {
            (Some(_), _) => String::new(),
            (None, Some((reason, _))) if !no_reason(reason) => {
                trf("No OCTO can be used right now: {0}.", &[reason])
            }
            (None, _) => tr("No OCTO is connected."),
        };
        json!({
            "connected": self.device.is_some() && self.settings.is_some() && self.names.is_some(),
            "missing": self.device.is_none() && self.problem.as_ref().is_none_or(|(reason, _)| no_reason(reason)),
            "name": self.device.as_ref().map_or("OCTO", |device| device.name.as_str()),
            "firmware": self.device.as_ref().map(|device| device.firmware),
            "problem": problem,
        })
    }

    fn host_of(&self, sensor: SoftwareSensor) -> Option<(usize, &HostSensorInfo)> {
        let id = self.fed_by.get(sensor.index())?.as_ref()?;
        self.host
            .iter()
            .enumerate()
            .find(|(_, host)| &host.id == id)
    }

    fn software_unit(&self, sensor: SoftwareSensor) -> Option<Unit> {
        self.host_of(sensor)
            .map(|(_, host)| host.unit)
            .or_else(|| self.units.get(sensor.index()).copied().flatten())
    }

    fn source_unfed(&self, raw: i32) -> bool {
        match usize::try_from(raw) {
            Ok(index @ 5..=20) => SoftwareSensor::new(index - 5)
                .and_then(|sensor| self.host_of(sensor))
                .is_some_and(|(_, host)| !values::fed_in_hundredths(host.unit)),
            _ => false,
        }
    }

    fn temperature_text(hundredths: Option<i32>) -> String {
        match hundredths {
            Some(value) => format!("{:.1} °C", f64::from(value) / 100.0),
            None => format!("{NO_VALUE} °C"),
        }
    }

    fn flow_text(tenths: u16) -> String {
        format!("{:.1} l/h", f64::from(tenths) / 10.0)
    }

    fn software_value(&self, sensor: SoftwareSensor) -> String {
        let index = sensor.index();
        self.status
            .as_ref()
            .and_then(|status| {
                Some((
                    status.software_sensors[index]?,
                    status.software_units[index],
                ))
            })
            .map_or_else(
                || NO_VALUE.to_string(),
                |(value, code)| values::held_text(value.0, code),
            )
    }

    fn source_name(names: &Names, raw: i32) -> String {
        match usize::try_from(raw) {
            Ok(index @ 0..=3) => TemperatureSensor::new(index)
                .map(|sensor| names.get(NameSlot::TemperatureSensor(sensor))),
            Ok(4) => Some(names.get(NameSlot::Flow)),
            Ok(index @ 5..=20) => SoftwareSensor::new(index - 5)
                .map(|sensor| names.get(NameSlot::SoftwareSensor(sensor))),
            _ => None,
        }
        .unwrap_or_else(|| {
            if raw == SOURCE_NONE {
                tr("No source")
            } else {
                trf("Source {0}", &[&raw])
            }
        })
    }

    fn source_value(&self, raw: i32) -> String {
        let reading = |raw: i32| {
            self.status
                .as_ref()
                .and_then(|status| fans::source_reading(status, raw))
        };
        match usize::try_from(raw) {
            Ok(index @ 5..=20) => SoftwareSensor::new(index - 5)
                .map_or_else(String::new, |sensor| self.software_value(sensor)),
            Ok(0..=3) => Self::temperature_text(reading(raw).map(i32::from)),
            Ok(4) => self.status.as_ref().map_or_else(String::new, |status| {
                Self::flow_text(status.flow_decilitres_per_hour)
            }),
            _ => String::new(),
        }
    }

    fn controller_sources(&self, settings: &Settings) -> Vec<i32> {
        let mut sources: Vec<i32> = TemperatureSensor::all()
            .map(|sensor| sensor.index() as i32)
            .collect();
        if Fan::all().any(|fan| settings.get(Setting::Source(fan)) == 4) {
            sources.push(4);
        }
        sources.extend(
            SoftwareSensor::all()
                .filter(|sensor| {
                    self.software_unit(*sensor)
                        .is_some_and(values::controller_reads)
                })
                .map(|sensor| 5 + sensor.index() as i32),
        );
        sources
    }

    fn scales_view(&self) -> Value {
        let Some(settings) = &self.settings else {
            return Value::Null;
        };
        Value::Array(
            Fan::all()
                .map(|fan| {
                    let Some(Some(scale)) = self.scales.get(fan.index()) else {
                        return Value::Null;
                    };
                    json!({
                        "key": scale.key,
                        "automatic": scale.automatic,
                        "top": scale.effective(settings.get(Setting::ChartMaximumSpeed(fan))),
                        "peak": scale.peak,
                    })
                })
                .collect(),
        )
    }

    fn fans_view(&self) -> Value {
        let (Some(settings), Some(names)) = (&self.settings, &self.names) else {
            return Value::Null;
        };
        let fan_views: Vec<Value> = Fan::all()
            .map(|fan| {
                let get = |setting: Setting| settings.get(setting);
                let source = get(Setting::Source(fan));
                let name = names.get(NameSlot::Fan(fan));
                let mode = i32::from(settings.mode(fan));
                let back = self.back.get(fan.index()).copied().flatten();
                json!({
                    "name": name,
                    "mode": mode,
                    "back": back.filter(|_| mode == 0),
                    "power": get(Setting::PowerPreset(fan)),
                    "source": source,
                    "source_name": Self::source_name(names, source),
                    "source_unfed": self.source_unfed(source),
                    "target": get(Setting::TargetTemperature(fan)),
                    "p": get(Setting::FactorP(fan)),
                    "i": get(Setting::FactorI(fan)),
                    "d": get(Setting::FactorD(fan)),
                    "reset_time": get(Setting::ResetTime(fan)),
                    "hysteresis": get(Setting::Hysteresis(fan)),
                    "startup": get(Setting::StartupTemperature(fan)),
                    "hold_min": get(Setting::HoldMinimumPower(fan)) != 0,
                    "start_boost": get(Setting::StartBoost(fan)) != 0,
                    "pump": is_pump(self.marks.get(fan.index()).copied().flatten(), &name),
                    "can_stop": guard::can_stop(settings, fan),
                    "min_power": get(Setting::MinimumPower(fan)),
                    "max_power": get(Setting::MaximumPower(fan)),
                    "fallback": get(Setting::FallbackPower(fan)),
                    "chart_max": get(Setting::ChartMaximumSpeed(fan)),
                    "speed_choice": fans::speed_choice(settings, fan),
                    "modes": 4,
                    "curve": fans::curve_of(settings, fan),
                })
            })
            .collect();
        let sources: Vec<Value> = self
            .controller_sources(settings)
            .into_iter()
            .map(|raw| json!({ "raw": raw, "name": Self::source_name(names, raw) }))
            .collect();
        json!({ "fans": fan_views, "sources": sources })
    }

    fn sensors_view(&self) -> Value {
        let (Some(settings), Some(names)) = (&self.settings, &self.names) else {
            return Value::Null;
        };
        let mut sensors = Vec::new();
        for sensor in TemperatureSensor::all() {
            let slot = NameSlot::TemperatureSensor(sensor);
            sensors.push(json!({
                "slot": slot.to_string(),
                "kind": 0,
                "number": sensor.number(),
                "name": names.get(slot),
                "offset": settings.get(Setting::TemperatureOffset(sensor)),
            }));
        }
        sensors.push(json!({
            "slot": NameSlot::Flow.to_string(),
            "kind": 1,
            "number": 1,
            "name": names.get(NameSlot::Flow),
        }));
        for sensor in SoftwareSensor::all() {
            let slot = NameSlot::SoftwareSensor(sensor);
            let host = self.host_of(sensor).map(|(_, host)| host);
            let scaling = self
                .scaling
                .get(sensor.index())
                .copied()
                .unwrap_or_default();
            sensors.push(json!({
                "slot": slot.to_string(),
                "kind": 2,
                "number": sensor.number(),
                "name": names.get(slot),
                "host_id": host.map_or("", |host| host.id.as_str()),
                "host_name": host.map_or_else(String::new, host_name),
                "scale": scaling.scale,
                "shift": scaling.offset,
            }));
        }
        let get = |setting| settings.get(setting);
        let flow = flow_view(
            get(Setting::FlowPulsesPerLitre),
            get(Setting::FlowCorrection),
        );
        let totals = totals_of(&Status::default()).map(|(name, _)| name);
        json!({ "sensors": sensors, "flow": flow, "totals": totals })
    }

    fn sources_view(&self) -> Value {
        let named = values::catalogue(&self.host, None, &self.fed_by);
        let mut named = named.iter();
        let sources: Vec<Value> = self
            .host
            .iter()
            .map(|sensor| {
                let state = sensor.id.starts_with(values::STATE_PREFIX);
                let named = if state { None } else { named.next() };
                json!({
                    "id": sensor.id,
                    "name": sensor.name,
                    "group": named.and_then(|named| named.path.last()),
                    "title": named.map_or(&sensor.name, |named| &named.title),
                    "offered": values::offered_to_software_sensors(sensor),
                })
            })
            .collect();
        json!({ "sources": sources })
    }

    fn inputs_in_use(&self) -> impl Iterator<Item = &InputValue> {
        self.inputs
            .iter()
            .filter(|input| self.inputs_running && input.active)
    }

    fn inputs_view(&self) -> Value {
        let icon = |name: &str| {
            if name.is_empty() {
                ""
            } else {
                icons::commands(name)
            }
        };
        let inputs: Vec<Value> = self
            .inputs_in_use()
            .map(|input| {
                let controls: Vec<Value> = input
                    .controls
                    .iter()
                    .map(|control| {
                        json!({
                            "id": control.id,
                            "kind": control.kind,
                            "name": control.name,
                            "icon": icon(&control.icon),
                        })
                    })
                    .collect();
                json!({
                    "id": input.id,
                    "name": input.name,
                    "unit": input.unit.symbol(),
                    "decimals": input.decimals,
                    "minimum": input.minimum,
                    "maximum": input.maximum,
                    "controls": controls,
                })
            })
            .collect();
        Value::Array(inputs)
    }

    fn profiles_view(&self) -> Value {
        let Some(settings) = &self.settings else {
            return Value::Null;
        };
        let profiles: Vec<Value> = self
            .saved
            .iter()
            .enumerate()
            .map(|(index, saved)| {
                let own = self.profile_names.get(index).map_or("", String::as_str);
                json!({
                    "name": profile_name(index + 1, own),
                    "own_name": own,
                    "saved": saved,
                })
            })
            .collect();
        json!({
            "active": settings.get(Setting::ActiveProfile),
            "modified": !self.profile_matches,
            "replaced": self.replaced,
            "profiles": profiles,
        })
    }

    fn global_view(&self) -> Value {
        let Some((profiles, active)) = &self.global else {
            return Value::Null;
        };
        let rows: Vec<Value> = profiles
            .profiles
            .iter()
            .enumerate()
            .map(|(index, profile)| {
                let loads = profile.actions.iter().find_map(|deed| match deed {
                    coldplate_ipc::Deed::DeviceProfile { profile, serial }
                        if coldplate_ipc::play::quadro_of(serial).is_none() =>
                    {
                        Some(*profile)
                    }
                    _ => None,
                });
                let quadros: Vec<Value> = profile
                    .actions
                    .iter()
                    .filter_map(|deed| match deed {
                        coldplate_ipc::Deed::DeviceProfile { profile, serial } => {
                            let serial = coldplate_ipc::play::quadro_of(serial)?;
                            let name = crate::readings::Source::quadro(serial).name;
                            Some(json!({ "name": name, "profile": profile }))
                        }
                        _ => None,
                    })
                    .collect();
                json!({
                    "name": profile.name,
                    "colour": format!("#{:06x}", profile.colour_at(index)),
                    "icon": if profile.icon.is_empty() { "" } else { icons::commands(&profile.icon) },
                    "device_profile": loads.unwrap_or(0),
                    "quadros": quadros,
                })
            })
            .collect();
        json!({
            "running": self.profiles_running,
            "automatic": profiles.automatic,
            "active": active,
            "profiles": rows,
        })
    }

    fn overrides_view(&self) -> Value {
        let overrides: Vec<Value> = Fan::all()
            .map(|fan| {
                let held = self.overrides.get(fan.index()).cloned().unwrap_or_default();
                json!({
                    "linked": held.linked,
                    "input_offset": held.input_offset,
                    "output_offset": held.output_offset,
                    "output_scale": held.output_scale,
                })
            })
            .collect();
        let allowed = self
            .device
            .as_ref()
            .is_some_and(|device| device.firmware >= OCTO_OVERRIDE_FROM);
        let trimmed = match (&self.settings, &self.names) {
            (Some(settings), Some(names)) if allowed => {
                fans::trimmed(settings, names, &self.marks, &self.apart)
            }
            _ => Vec::new(),
        };
        json!({
            "overrides": overrides,
            "allowed": allowed,
            "trim": {
                "fans": trimmed.iter().map(|fan| fan.index()).collect::<Vec<_>>(),
                "offset": self.trim,
            },
        })
    }

    fn notice_view(&self) -> Value {
        let Some(notice) = &self.notice else {
            return Value::Null;
        };
        let name = |fan: u8| match (&self.names, Fan::from_number(usize::from(fan))) {
            (Some(names), Some(fan)) => names.get(NameSlot::Fan(fan)),
            _ => trf("output {0}", &[&fan]),
        };
        json!({ "text": notice.text(&name), "profile": notice.profile, "last": notice.last })
    }

    fn live_view(&self) -> Value {
        let host: Vec<String> = self
            .host
            .iter()
            .enumerate()
            .map(|(index, sensor)| {
                let value = self.host_values.get(index).copied().flatten();
                let measured = !made_by_coldplate(&sensor.id);
                if measured {
                    measured_text(value, &sensor.id, sensor.unit)
                } else {
                    host_text(value, sensor.unit)
                }
            })
            .collect();
        let inputs: Vec<Option<f64>> = self
            .inputs_in_use()
            .map(|input| {
                let id = input.host_id();
                let index = self.host.iter().position(|sensor| sensor.id == id)?;
                let value = self.host_values.get(index).copied().flatten()?;
                Some(value as f64 / 100.0)
            })
            .collect();
        let (Some(status), Some(settings)) = (&self.status, &self.settings) else {
            return json!({ "time": self.time, "host": host, "inputs": inputs });
        };
        let alarms: Vec<String> = Fan::all()
            .filter(|fan| status.alarms_now.fan(fan.index()))
            .map(NameSlot::Fan)
            .chain(
                TemperatureSensor::all()
                    .filter(|sensor| status.alarms_now.temperature(sensor.index()))
                    .map(NameSlot::TemperatureSensor),
            )
            .chain(status.alarms_now.flow().then_some(NameSlot::Flow))
            .map(|slot| match &self.names {
                Some(names) => names.get(slot),
                None => slot.to_string(),
            })
            .collect();
        let fan_views: Vec<Value> = Fan::all()
            .map(|fan| {
                let measured = status.fans[fan.index()];
                json!({
                    "rpm": measured.rpm,
                    "output": measured.power_centipercent,
                    "voltage": measured.voltage_centivolts,
                    "current": measured.current_milliamps,
                    "watts": measured.power_centiwatts,
                    "controller": measured.controller_centipercent,
                    "source_value": self.source_value(settings.get(Setting::Source(fan))),
                    "no_speed": measured.no_speed,
                    "boosting": measured.boosting,
                    "input_offset": measured.input_offset,
                    "output_offset": measured.output_offset,
                    "output_scale": measured.output_scale,
                })
            })
            .collect();
        let mut sensors: Vec<String> = TemperatureSensor::all()
            .map(|sensor| {
                Self::temperature_text(
                    status.temperatures[sensor.index()].map(|value| i32::from(value.0)),
                )
            })
            .collect();
        sensors.push(Self::flow_text(status.flow_decilitres_per_hour));
        sensors.extend(SoftwareSensor::all().map(|sensor| self.software_value(sensor)));
        let sources: serde_json::Map<String, Value> = (0..=20)
            .map(|raw| (raw.to_string(), Value::String(self.source_value(raw))))
            .collect();
        json!({
            "time": self.time,
            "fans": fan_views,
            "sensors": sensors,
            "totals": totals_of(status).map(|(_, value)| value),
            "sources": sources,
            "host": host,
            "inputs": inputs,
            "alarms": alarms,
            "moment": Moment::new(self.time, status).view(),
        })
    }
}

fn totals_of(status: &Status) -> [(String, String); 2] {
    let watts = f64::from(status.total_power_centiwatts) / 100.0;
    let volts = f64::from(status.supply_centivolts) / 100.0;
    [
        (tr("Power of all fans"), format!("{watts:.1} W")),
        (tr("Supply voltage"), format!("{volts:.2} V")),
    ]
}

pub fn flow_view(pulses: i32, correction: i32) -> Value {
    let table: Vec<Value> = FlowSensorType::ALL
        .iter()
        .map(|&sensor| {
            let by = |coolant: Coolant, small_fittings: bool| {
                FlowSensorChoice {
                    sensor,
                    coolant,
                    small_fittings,
                }
                .pulses()
            };
            let by_coolant: Vec<[u16; 2]> = Coolant::ALL
                .iter()
                .map(|&coolant| [by(coolant, false), by(coolant, true)])
                .collect();
            json!({
                "name": sensor.name(),
                "minds_fittings": sensor.minds_fittings(),
                "pulses": by_coolant,
            })
        })
        .collect();
    json!({
        "pulses": pulses,
        "correction": correction,
        "sensors": table,
    })
}

fn no_reason(reason: &str) -> bool {
    reason.is_empty() || reason == "none is connected"
}

fn host_name(sensor: &HostSensorInfo) -> String {
    match sensor.folder.last() {
        Some(hardware) => trf("{0}: {1}", &[hardware, &sensor.name]),
        None => sensor.name.clone(),
    }
}

fn profile_name(profile: usize, own: &str) -> String {
    if own.is_empty() {
        trf("Profile {0}", &[&profile])
    } else {
        own.to_string()
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{
        FanMode, NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    };

    use super::*;

    fn connected(mode: FanMode) -> Seen {
        let sealed = |id: u8, len: usize| {
            let mut report = vec![0u8; len];
            report[0] = id;
            report[2] = 2;
            seal_report(&mut report);
            report
        };
        let report = sealed(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN);
        let mut settings = Settings::from_report(&report).unwrap();
        for fan in Fan::all() {
            settings.set_mode(fan, mode).unwrap();
            settings.set(Setting::PowerPreset(fan), 5000).unwrap();
        }
        let mut seen = Seen::default();
        for event in [
            Event::Device {
                device: Some(DeviceInfo {
                    name: "OCTO".into(),
                    serial: "12345-00042".into(),
                    firmware: 1021,
                    hardware: 1000,
                }),
                connection: 1,
            },
            Event::Settings {
                report: hex::encode(settings.as_report()),
            },
            Event::Names {
                report: hex::encode(&sealed(NAMES_REPORT_ID, NAMES_REPORT_LEN)),
            },
        ] {
            seen.take(&event);
        }
        seen
    }

    #[test]
    fn the_page_learns_the_way_back_of_a_held_fan_and_what_quieter_leaves_out() {
        let mut back = vec![None; Fan::COUNT];
        back[1] = Some(2);
        let mut apart = vec![false; Fan::COUNT];
        apart[1] = true;
        let event = Event::Overrides {
            overrides: Vec::new(),
            trim: -10.0,
            back,
            apart,
        };
        let mut seen = connected(FanMode::PowerPreset);
        let topics = seen.take(&event);
        assert!(topics.contains(&"fans") && topics.contains(&"overrides"));
        let fans = seen.topic("fans");
        assert_eq!(
            [&fans["fans"][0]["back"], &fans["fans"][1]["back"]],
            [&Value::Null, &json!(2)]
        );
        assert_eq!(
            seen.topic("overrides")["trim"]["fans"],
            json!([0, 2, 3, 4, 5, 6, 7])
        );
        let mut seen = connected(FanMode::Curve);
        seen.take(&event);
        assert_eq!(seen.topic("fans")["fans"][1]["back"], Value::Null);
    }

    #[test]
    fn the_totals_of_the_octo_are_named_and_shown_as_in_the_window() {
        let mut seen = connected(FanMode::Curve);
        let status = Status {
            firmware: 1021,
            supply_centivolts: 1217,
            total_power_centiwatts: 1234,
            ..Status::default()
        };
        seen.take(&Event::Sample(Sample {
            octo_save_pending: false,
            time: 1,
            report: Some(hex::encode(&status.to_report())),
            units: Vec::new(),
            host: Vec::new(),
            fine: Default::default(),
        }));
        let names = [tr("Power of all fans"), tr("Supply voltage")];
        assert_eq!(seen.topic("sensors")["totals"], json!(names));
        assert_eq!(seen.topic("live")["totals"], json!(["12.3 W", "12.17 V"]));
    }
}
