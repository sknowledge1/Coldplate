use coldplate_ipc::aquaero::Feeds;
use coldplate_ipc::assistant::{Access, Command, Reading};
use coldplate_ipc::graph::Graph;
use coldplate_ipc::play::{RuleCondition, quadro_of};
use coldplate_proto::octo::{
    FanMode, TemperatureSensor, alarm_settings_differ, alarms_raised_at_once, output_differs,
};
use serde_json::{Value, json};

use super::writes::Keeping;
use super::*;

#[derive(Default)]
pub(super) struct Assistant {
    readings: HashMap<String, (i64, Instant)>,
    loads: VecDeque<Instant>,
    pub(super) last: HashMap<String, Instant>,
    activity: VecDeque<String>,
    pub(super) problem: Option<String>,
    pub(super) warnings: Vec<String>,
}

type Refusal = (&'static str, String);

#[derive(Default)]
pub(super) struct Reached {
    hosts: HashSet<String>,
    software: [bool; SoftwareSensor::COUNT],
    fans: [bool; Fan::COUNT],
}

#[cfg(test)]
impl Assistant {
    pub(super) fn hear_for_test(&mut self, id: &str, hundredths: i64, now: Instant) {
        self.readings.insert(id.to_owned(), (hundredths, now));
    }
}

impl Reached {
    fn reads(&self, id: &str) -> bool {
        if id.starts_with("host/remote/")
            || id
                .strip_prefix("host/")
                .is_some_and(|id| self.hosts.contains(id))
        {
            return true;
        }
        match Source::parse(id, &[], &[]) {
            Some(Source::Software(sensor, _)) => self.software[sensor.index()],
            Some(Source::Fan(fan, _)) => self.fans[fan.index()],
            Some(Source::TotalPower | Source::TotalCurrent) => self.fans.contains(&true),
            _ => self.hosts.contains(&format!("state/{id}")),
        }
    }

    fn spread(&mut self, config: &Config) {
        loop {
            let before = self.hosts.len();
            for (slot, id) in self.software.iter_mut().zip(&config.software_sensors) {
                *slot = id
                    .as_ref()
                    .is_some_and(|id| self.hosts.contains(id) || id.starts_with("remote/"));
            }
            for sensor in &config.play.sensors {
                if sensor.graph.sources().any(|id| self.reads(id)) {
                    self.hosts.insert(sensor.host_id());
                }
            }
            for action in &config.play.actions {
                if action.graph.sources().any(|id| self.reads(id)) {
                    self.hosts.insert(action.host_id());
                }
            }
            if before == self.hosts.len() {
                break;
            }
        }
    }

    pub(super) fn unsafe_action(&self, action: &coldplate_ipc::play::OutputAction) -> bool {
        !matches!(
            action.action,
            Action::None
                | Action::Sound { .. }
                | Action::Popup { .. }
                | Action::Notification { .. }
                | Action::Log { .. }
                | Action::Journal { .. }
                | Action::Email { .. }
                | Action::Mqtt { .. }
        ) && action.graph.sources().any(|id| self.reads(id))
    }

    pub(super) fn unsafe_condition(&self, condition: &RuleCondition) -> bool {
        matches!(condition,RuleCondition::Compare{value,..} if self.reads(value))
    }

    fn acting(&self, config: &Config) -> bool {
        config
            .play
            .profiles
            .rules
            .iter()
            .flat_map(|rule| &rule.conditions)
            .any(|condition| self.unsafe_condition(condition))
            || config
                .play
                .actions
                .iter()
                .any(|action| self.unsafe_action(action))
    }

    fn trace_active(&mut self, config: &Config, device: Option<&Device>) {
        loop {
            self.spread(config);
            let Some(device) = device else { return };
            let before = self.fans;
            for fan in Fan::all() {
                let mut leader = fan;
                for _ in 0..Fan::COUNT {
                    if self.linked(config, leader) || self.feeds(&device.settings, leader) {
                        self.fans[fan.index()] = true;
                        break;
                    }
                    let FanMode::Follows(next) = device.settings.mode(leader) else {
                        break;
                    };
                    leader = next;
                }
            }
            if self.fans == before {
                return;
            }
        }
    }

    fn linked(&self, config: &Config, fan: Fan) -> bool {
        config.play.overrides.get(fan.index()).is_some_and(|link| {
            link.linked
                && [&link.input_source, &link.output_source, &link.scale_source]
                    .iter()
                    .any(|id| self.reads(id))
        })
    }

    fn feeds(&self, settings: &Settings, fan: Fan) -> bool {
        settings
            .fed_by(fan)
            .is_some_and(|sensor| self.software[sensor.index()])
    }

    fn check(
        &mut self,
        config: &Config,
        device: Option<&Device>,
        names: Option<&Names>,
        settings: &[&Settings],
    ) -> Result<(), Refusal> {
        loop {
            self.spread(config);
            if self.acting(config) {
                return Err((
                    "reaches-action",
                    tr(
                        "Remove the Home Assistant value from the rule or output action that can make changes.",
                    ),
                ));
            }
            let before = self.fans;
            if settings.is_empty()
                && (self.software.contains(&true) || Fan::all().any(|fan| self.linked(config, fan)))
            {
                return Err(("no-device", tr("Connect the OCTO to check the fans first.")));
            }
            for &report in settings {
                for fan in Fan::all() {
                    let mut leader = fan;
                    let mut linked = false;
                    let mut fed = false;
                    for _ in 0..=Fan::COUNT {
                        linked |= self.linked(config, leader);
                        fed |= self.feeds(report, leader);
                        if let FanMode::Follows(next) = report.mode(leader) {
                            leader = next;
                        } else {
                            break;
                        }
                    }
                    if !linked && !fed {
                        continue;
                    }
                    let number = fan.number();
                    if device.is_none_or(|device| pump(config, device, names, fan)) {
                        return Err((
                            "reaches-pump",
                            trf(
                                "Disconnect the Home Assistant value from the pump on output {0}.",
                                &[&number],
                            ),
                        ));
                    }
                    if report.get(Setting::FanSpeedAlarm(fan)) != 0 {
                        return Err((
                            "speed-alarm",
                            trf(
                                "Fan {0} has a speed alarm. Disconnect its Home Assistant value.",
                                &[&number],
                            ),
                        ));
                    }
                    if guard::least_output(report, fan) <= 0
                        || guard::leader(report, fan).is_none_or(|(_, mode)| {
                            matches!(mode, FanMode::Unknown(_))
                                || (linked && mode == FanMode::PowerPreset)
                        })
                    {
                        return Err((
                            "can-stop",
                            trf(
                                "Fan {0} can stop. Disconnect its Home Assistant value.",
                                &[&number],
                            ),
                        ));
                    }
                    self.fans[fan.index()] = true;
                }
            }
            if before == self.fans {
                return Ok(());
            }
        }
    }
}

fn pump(config: &Config, device: &Device, names: Option<&Names>, fan: Fan) -> bool {
    let mark = config
        .pump_marks
        .get(&device.info.serial)
        .and_then(|marks| marks.get(&(fan.number() as u8)))
        .copied();
    coldplate_ipc::is_pump(
        mark,
        &names.unwrap_or(&device.names).get(NameSlot::Fan(fan)),
    )
}

fn bad_profile() -> Refusal {
    (
        "unsafe-profile",
        tr(
            "Choose a global profile with at most one OCTO profile and no button or profile actions.",
        ),
    )
}

fn unavailable() -> Refusal {
    (
        "missing-profile",
        tr("Save the OCTO profile on this computer first."),
    )
}

fn refused() -> Refusal {
    (
        "not-allowed",
        tr("This control is not available to Home Assistant."),
    )
}

fn limit() -> Refusal {
    (
        "rate-limit",
        tr("Too many changes from Home Assistant. Wait before trying again."),
    )
}

impl Session {
    pub(super) fn access_in<'a>(&self, config: &'a Config) -> Option<&'a Access> {
        Some(
            &config
                .accounts
                .home_assistant
                .get(self.mark.as_ref()?)?
                .access,
        )
    }

    pub(super) fn append_sources(&self, sensors: &mut Vec<HostSensorInfo>) {
        if let Some(access) = self.access_in(&self.config) {
            sensors.extend(
                access
                    .sources
                    .iter()
                    .filter(|source| source.valid())
                    .map(|source| HostSensorInfo {
                        id: source.host_id(),
                        name: source.name.clone(),
                        unit: source.unit,
                        folder: Vec::new(),
                    }),
            );
        }
    }

    pub(super) fn catalogue_controls(&self, access: &Access) -> Vec<Value> {
        let mut controls = Vec::new();
        let play = &self.config.play;
        if access.control {
            if self.running().profiles && !play.profiles.automatic {
                let options: Vec<_> = access
                    .profiles
                    .iter()
                    .filter_map(|&key| {
                        let profile = play
                            .profiles
                            .profiles
                            .get(usize::from(key).checked_sub(1)?)?;
                        Some(json!({"key":key,"name":profile.name}))
                    })
                    .collect();
                if !options.is_empty() {
                    controls.push(json!({"type":"select","id":"host/coldplate/global-profile","options":options}));
                }
            }
            if self.running().inputs {
                for input in &play.inputs {
                    if input.active && access.inputs.contains(&input.id) {
                        controls.push(json!({"type":"number","id":format!("host/{}",input.host_id()),"name":input.name,"unit":input.unit,"min":input.minimum,"max":input.maximum,"step":input.step()}));
                    }
                }
            }
        }
        if access.values {
            for source in &access.sources {
                if source.valid() {
                    controls.push(json!({"type":"feed","id":format!("host/{}",source.host_id()),"name":source.name,"unit":source.unit,"min":source.min_hundredths as f64/100.0,"max":source.max_hundredths as f64/100.0,"age":source.age}));
                }
            }
        }
        controls
    }

    fn profile_settings(device: &Device, number: u8) -> Result<Settings, Refusal> {
        Self::check_profile(number).map_err(|_| unavailable())?;
        let bytes = device
            .profiles
            .load(number)
            .ok()
            .flatten()
            .ok_or_else(unavailable)?;
        let report = Settings::from_report(&bytes).map_err(|_| unavailable())?;
        Ok(Self::as_profile(&report, number))
    }

    fn only_loads_on_quadros(&self, global: u8) -> bool {
        let profiles = &self.config.play.profiles.profiles;
        let chosen = usize::from(global)
            .checked_sub(1)
            .and_then(|at| profiles.get(at));
        let mut targets = chosen.into_iter().flat_map(|chosen| {
            chosen.actions.iter().filter_map(|deed| match deed {
                Deed::DeviceProfile { serial, .. } => Some(quadro_of(serial).is_some()),
                _ => None,
            })
        });
        targets
            .next()
            .is_some_and(|quadro| quadro && targets.all(|quadro| quadro))
    }

    fn plan_profile(
        &self,
        config: &Config,
        key: u8,
        reached: &mut Reached,
    ) -> Result<Option<Settings>, Refusal> {
        let item = config
            .play
            .profiles
            .profiles
            .get(usize::from(key).checked_sub(1).ok_or_else(bad_profile)?)
            .ok_or_else(bad_profile)?;
        let (mut proposed, mut chosen) = (None, false);
        reached.hosts.insert(GLOBAL_PROFILE.into());
        reached.hosts.insert("state/octo/profile".into());
        for deed in &item.actions {
            match deed {
                // The rules above are about the OCTO. A QUADRO loads its profile as from the window.
                Deed::DeviceProfile { serial, .. } if quadro_of(serial).is_some() => {}
                Deed::DeviceProfile { profile, serial } if !chosen => {
                    chosen = true;
                    let device = self.device.as_ref().ok_or_else(unavailable)?;
                    if !serial.is_empty() && serial != &device.info.serial {
                        return Err(unavailable());
                    }
                    let active = u8::try_from(device.settings.get(Setting::ActiveProfile))
                        .map_err(|_| unavailable())?;
                    if active == *profile {
                        continue;
                    }
                    let baseline = Self::profile_settings(device, active)?;
                    let next = Self::profile_settings(device, *profile)?;
                    for before in [&device.settings, &baseline] {
                        if alarm_settings_differ(before, &next)
                            || !alarms_raised_at_once(before, &next, self.reading.0.as_ref())
                                .is_empty()
                        {
                            return Err((
                                "alarm-change",
                                tr("This profile changes an alarm or could set one off."),
                            ));
                        }
                        for fan in Fan::all() {
                            if output_differs(before, &next, fan) {
                                if pump(config, device, None, fan) {
                                    return Err((
                                        "reaches-pump",
                                        tr("This profile changes a pump or a fan it follows."),
                                    ));
                                }
                                if next.get(Setting::FanSpeedAlarm(fan)) != 0 {
                                    return Err((
                                        "speed-alarm",
                                        tr("This profile changes a fan with a speed alarm."),
                                    ));
                                }
                                reached.fans[fan.index()] = true;
                                reached.hosts.insert("state/octo/alarm".into());
                            }
                        }
                    }
                    proposed = Some(next);
                }
                Deed::ShowPage { .. } | Deed::DesktopPage { .. } => {}
                _ => return Err(bad_profile()),
            }
        }
        Ok(proposed)
    }

    pub(super) fn blocked_for_quadro(&self) -> Reached {
        self.reached_from(self.virtual_inputs().filter(|host| {
            host.starts_with("quadro/") && host.contains("/soft")
                || host.starts_with("hwmon/quadro")
        }))
    }

    pub(super) fn blocked_for_overrides(&self) -> Reached {
        self.reached_from(std::iter::empty())
    }

    pub(super) fn blocked_for_aquaero(&self) -> Reached {
        let octo = self.config.software_sensors.iter().flatten();
        let switched = self
            .access_in(&self.config)
            .is_some_and(|access| !access.profiles.is_empty());
        self.reached_from(
            self.virtual_inputs()
                .chain(octo.map(String::as_str))
                .filter(|host| Feeds::loops(host))
                .chain(
                    [GLOBAL_PROFILE, "state/octo/profile"]
                        .into_iter()
                        .filter(|_| switched),
                ),
        )
    }

    fn virtual_inputs(&self) -> impl Iterator<Item = &str> {
        self.config
            .play
            .graphs()
            .flat_map(Graph::sources)
            .filter_map(|id| id.strip_prefix("host/"))
    }

    fn reached_from<'a>(&self, hosts: impl Iterator<Item = &'a str>) -> Reached {
        let mut reached = self.sources(&self.config);
        reached.hosts.extend(hosts.map(str::to_owned));
        reached.trace_active(&self.config, self.device.as_ref());
        reached
    }

    fn sources(&self, config: &Config) -> Reached {
        let mut reached = Reached::default();
        if let Some(access) = self.access_in(config) {
            reached
                .hosts
                .extend(access.inputs.iter().map(|id| format!("input/{id}")));
            reached
                .hosts
                .extend(access.sources.iter().map(|source| source.host_id()));
        }
        reached
    }

    fn checked(
        &self,
        config: &Config,
        reached: &mut Reached,
        extra: Option<&Settings>,
        names: Option<&Names>,
    ) -> Result<(), Refusal> {
        let mut settings: Vec<&Settings> = extra.into_iter().collect();
        let mut stored = Vec::new();
        if let Some(device) = &self.device {
            settings.push(&device.settings);
            for number in 1..=PROFILE_COUNT {
                if let Some(raw) = device.profiles.load(number).map_err(|_| unavailable())? {
                    stored.push(Settings::from_report(&raw).map_err(|_| unavailable())?);
                }
            }
        }
        settings.extend(&stored);
        reached.check(config, self.device.as_ref(), names, &settings)
    }

    pub(super) fn check_recovery_sources(&self, next: &Settings) -> Result<(), String> {
        self.check_poweradjust(&self.config, Some(next), None)?;
        if !self.has_sources(&self.config) {
            return Ok(());
        }
        self.sources(&self.config)
            .check(&self.config, self.device.as_ref(), None, &[next])
            .map_err(|(_, message)| message)
    }

    pub(super) fn remote_settings(
        &self,
        settings: Option<&Settings>,
        names: Option<&Names>,
    ) -> Result<(), String> {
        self.check_remote_settings(&self.config, settings, names)
    }

    pub(super) fn check_remote_settings(
        &self,
        config: &Config,
        settings: Option<&Settings>,
        names: Option<&Names>,
    ) -> Result<(), String> {
        self.check_poweradjust(config, settings, names)?;
        if !self.has_sources(config) {
            return Ok(());
        }
        self.checked(config, &mut self.sources(config), settings, names)
            .map_err(|(_, message)| message)
    }

    fn has_sources(&self, config: &Config) -> bool {
        let on_quadros = config.play.quadro_overrides.iter();
        let mut overrides = config
            .play
            .overrides
            .iter()
            .chain(on_quadros.flat_map(|unit| &unit.channels));
        self.access_in(config)
            .is_some_and(|a| !a.inputs.is_empty() || !a.sources.is_empty())
            || Reached::default().acting(config)
            || config
                .software_sensors
                .iter()
                .flatten()
                .any(|id| id.starts_with("remote/"))
            || config
                .play
                .graphs()
                .any(|graph| graph.sources().any(|id| id.starts_with("host/remote/")))
            || overrides.any(|link| {
                [&link.input_source, &link.output_source, &link.scale_source]
                    .iter()
                    .any(|id| id.starts_with("host/remote/"))
            })
    }

    pub(super) fn check_change(&self, config: &mut Config) -> Result<(), String> {
        self.check_poweradjust(config, None, None)?;
        self.check_loops(config)?;
        let old = self.access_in(&self.config).cloned().unwrap_or_default();
        let mut access = self.access_in(config).cloned().unwrap_or_default();
        let mut before = self.config.play.clone();
        let now = &config.play.profiles.profiles;
        if now.len() == before.profiles.profiles.len() {
            for (before, now) in before.profiles.profiles.iter_mut().zip(now) {
                if before.actions == now.actions {
                    before.clone_from(now);
                }
            }
        }
        access.profiles.retain(|&key| {
            let i = usize::from(key).wrapping_sub(1);
            now.get(i)
                .is_some_and(|now| Some(now) == before.profiles.profiles.get(i))
        });
        access.inputs.retain(|id| {
            config
                .play
                .inputs
                .iter()
                .any(|item| item.id == *id && item.active)
        });
        if let Some(mark) = &self.mark
            && let Some(entry) = config.accounts.home_assistant.get_mut(mark)
        {
            entry.access = access.clone();
        }
        let new_profile = access.profiles.difference(&old.profiles).next().is_some();
        let wiring =
            config.play != before || config.software_sensors != self.config.software_sensors;
        let mut reached = self.sources(config);
        if new_profile || wiring && !access.profiles.is_empty() {
            for &key in &access.profiles {
                self.plan_profile(config, key, &mut reached)
                    .map_err(|(_, message)| message)?;
            }
        }
        let enabled = (access.control && !old.control) || (access.values && !old.values);
        let added = !access.inputs.is_subset(&old.inputs)
            || access
                .sources
                .iter()
                .any(|source| !old.sources.contains(source));
        if new_profile
            || added
            || enabled
            || wiring && (self.has_sources(config) || !access.profiles.is_empty())
        {
            self.checked(config, &mut reached, None, None)
                .map_err(|(_, message)| message)?;
        }
        Ok(())
    }

    pub(super) fn check_access(&self, wanted: &Access) -> Result<(), String> {
        let mut ids = HashSet::new();
        if wanted.sources.len() > 64
            || wanted
                .sources
                .iter()
                .any(|source| !source.valid() || !ids.insert(&source.id))
        {
            return Err(tr(
                "Use up to 64 different value IDs, a low and high limit and an age from 1 to 600 seconds.",
            ));
        }
        if wanted.inputs.iter().any(|id| {
            !self
                .config
                .play
                .inputs
                .iter()
                .any(|item| item.id == *id && item.active)
        }) || wanted
            .profiles
            .iter()
            .any(|&key| !self.config.play.profiles.has(key))
        {
            return Err(tr(
                "Choose an active input value or an existing global profile.",
            ));
        }
        if self.config.service.safe_mode && (wanted.control || wanted.values) {
            return Err(tr(
                "Leave safe mode before allowing changes from Home Assistant.",
            ));
        }
        Ok(())
    }

    pub(super) fn make_water_difference(&mut self, room: &str, water: u8) -> Outcome {
        use coldplate_ipc::graph::{Block, Graph, Input, Kind};
        if !self.access_in(&self.config).is_some_and(|access| {
            access
                .sources
                .iter()
                .any(|source| source.id == room && source.unit == Unit::Celsius)
        }) || TemperatureSensor::from_number(usize::from(water)).is_none()
        {
            return Outcome::failed(tr(
                "Choose an OCTO temperature sensor and a room temperature in degrees Celsius.",
            ));
        }
        let mut sensors = self.config.play.sensors.clone();
        let id = "water-minus-room".to_owned();
        if sensors.iter().any(|item| item.id == id) {
            return Outcome::failed(tr(
                "Water minus room already exists. Edit it in Virtual Sensors.",
            ));
        }
        let mut subtract = Block::new(3, Kind::Subtract, 305.0, 155.0);
        subtract.inputs = vec![Input::From { from: 1 }, Input::From { from: 2 }];
        let mut out = Block::new(4, Kind::Out, 590.0, 155.0);
        out.inputs = vec![Input::From { from: 3 }];
        sensors.push(VirtualSensor {
            id,
            name: tr("Water minus room"),
            active: true,
            unit: Unit::Celsius,
            keep: false,
            graph: Graph {
                blocks: vec![
                    Block::new(1, Kind::source(format!("octo/sensor{water}")), 30.0, 40.0),
                    Block::new(2, Kind::source(format!("host/remote/{room}")), 30.0, 265.0),
                    subtract,
                    out,
                ],
            },
        });
        self.set_virtual_sensors(sensors)
    }

    pub(super) fn reset_remote_input(&mut self, id: &str) -> Outcome {
        let Some(input) = self.config.play.inputs.iter().find(|input| input.id == id) else {
            return Outcome::failed(refused().1);
        };
        match self.set_input(id, input.startup, Instant::now()) {
            Ok(()) => Outcome::done(vec![self.inputs_event()]),
            Err(message) => Outcome::failed(message),
        }
    }

    pub(super) fn clear_readings(&mut self) {
        self.assistant.readings.clear();
    }

    pub(super) fn remote_sample(&mut self, host: &mut Vec<Option<i64>>, now: Instant) -> Reached {
        let mut reached = self.sources(&self.config);
        let problem = if self.has_sources(&self.config) {
            self.checked(&self.config, &mut reached, None, None)
                .err()
                .map(|(_, message)| message)
        } else {
            None
        };
        if problem.is_some() {
            reached.trace_active(&self.config, self.device.as_ref());
        }
        if self.assistant.problem != problem {
            if let Some(message) = &problem {
                self.events.note(message);
            }
            self.assistant.problem = problem;
        }
        if let Some(entry) = self
            .mark
            .as_ref()
            .and_then(|mark| self.config.accounts.home_assistant.get(mark))
        {
            let running = entry.on
                && entry.access.values
                && !self.config.service.safe_mode
                && !self.asleep
                && !self.standing_by
                && self.assistant.problem.is_none();
            for source in entry.access.sources.iter().filter(|source| source.valid()) {
                let value = self
                    .assistant
                    .readings
                    .get(&source.id)
                    .and_then(|&(value, at)| {
                        (running
                            && now.saturating_duration_since(at)
                                < Duration::from_secs(u64::from(source.age)))
                        .then_some(value)
                    });
                if value.is_none() {
                    self.assistant.readings.remove(&source.id);
                }
                host.push(value);
            }
        }
        reached
    }

    pub(super) fn protect_sensors(
        &mut self,
        reached: &Reached,
        status: &Status,
        now: Instant,
        values: &mut [Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
    ) {
        let Some(device) = self.device.as_ref() else {
            return;
        };
        let serial = &device.info.serial;
        let old = self.state.stored.held_sensors.get(serial);
        if old.is_none() && self.assistant.problem.is_none() && self.assistant.warnings.is_empty() {
            return;
        }
        let mut hold = BTreeMap::new();
        let settings = &device.settings;
        for fan in Fan::all() {
            let Some((leader, mode)) = guard::leader(settings, fan) else {
                continue;
            };
            if mode == FanMode::PowerPreset {
                continue;
            }
            let Some(sensor) = settings
                .get(Setting::Source(leader))
                .checked_sub(SOFTWARE_SOURCE_FIRST)
                .and_then(|index| usize::try_from(index).ok())
                .filter(|&i| i < values.len())
            else {
                continue;
            };
            let was_held = old
                .and_then(|kept| kept.get(&sensor))
                .is_some_and(|fans| fans & (1 << leader.index()) != 0);
            if was_held
                && self.config.software_sensors[sensor]
                    .as_ref()
                    .is_none_or(|id| {
                        reached.software[sensor] || !self.host_sensors.iter().any(|s| s.id == *id)
                    })
                || reached.software[sensor]
                    && (pump(&self.config, device, None, fan)
                        || settings.get(Setting::FanSpeedAlarm(fan)) != 0
                        || guard::least_output(settings, fan) <= 0)
            {
                *hold.entry(sensor).or_insert(0_u8) |= 1 << leader.index();
            }
        }
        let mut warnings = Vec::new();
        for (&sensor, &leaders) in &hold {
            let mut temperature = None;
            let mut fallback = false;
            let mut below = false;
            let mut affected = Vec::new();
            for fan in Fan::all() {
                if settings.get(Setting::Source(fan)) != SOFTWARE_SOURCE_FIRST + sensor as i32
                    || matches!(
                        settings.mode(fan),
                        FanMode::PowerPreset | FanMode::Follows(_)
                    )
                {
                    continue;
                }
                let seen = status.fans[fan.index()];
                if leaders & (1 << fan.index()) != 0 {
                    affected.push(format!(
                        "{} ({} %)",
                        fan.number(),
                        settings.get(Setting::FallbackPower(fan)) as f64 / 100.0
                    ));
                }
                if let Some((raw, expected)) = guard::holding(settings, fan, seen.input_offset) {
                    fallback |= temperature.is_some_and(|other| other != raw);
                    temperature = Some(raw);
                    below |= (i32::from(seen.power_centipercent) - expected).abs() > 1;
                } else {
                    fallback = true;
                }
            }
            values[sensor] = temperature
                .filter(|_| !fallback)
                .map(|raw| SoftwareSensorValue::Temperature(Temperature(raw)));
            let message = if values[sensor].is_none() {
                tr("There is no common holding temperature. The OCTO falls back after 15 seconds.")
            } else if below {
                tr(
                    "Coldplate is sending a holding temperature. Check the output power. It differs from the expected power.",
                )
            } else {
                tr(
                    "Coldplate is sending a holding temperature to keep the controller at its highest power.",
                )
            };
            warnings.push(trf("Choose another source for software sensor {0} or change the controller. Outputs and fallback power in brackets: {1}. {2}",&[&(sensor+1),&affected.join(", "),&message]));
        }
        if old.cloned().unwrap_or_default() != hold {
            if hold.is_empty() {
                self.state.stored.held_sensors.remove(serial);
            } else {
                self.state.stored.held_sensors.insert(serial.clone(), hold);
            }
            self.state.touch(now);
        }
        if self.assistant.warnings != warnings {
            for warning in &warnings {
                self.events.note(warning);
            }
            self.assistant.warnings = warnings;
        }
    }

    pub(super) fn activity(&self) -> Vec<String> {
        let mut lines: Vec<_> = self
            .assistant
            .problem
            .iter()
            .chain(&self.assistant.warnings)
            .chain(&self.assistant.activity)
            .cloned()
            .collect();
        if let Some(access) = self.access_in(&self.config) {
            for source in &access.sources {
                if let Some((hundredths, _)) = self.assistant.readings.get(&source.id) {
                    lines.push(trf(
                        "Last reading for {0} was {1} {2}.",
                        &[
                            &source.name,
                            &(*hundredths as f64 / 100.0),
                            &source.unit.symbol(),
                        ],
                    ));
                } else {
                    lines.push(trf("{0} has no current value.", &[&source.name]));
                }
            }
        }
        lines
    }

    fn remember_command(&mut self, message: String) {
        self.events.note(&message);
        self.assistant.activity.push_front(message);
        self.assistant.activity.truncate(3);
    }

    pub(crate) fn apply_home_assistant(
        &mut self,
        command: Command,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> (Vec<Event>, String) {
        let mut recovery = Vec::new();
        match self.run_remote(command, port, now, &mut recovery) {
            Ok((events, message)) => {
                if let Some(message) = message {
                    self.remember_command(message);
                }
                (events, json!({"ok":true}).to_string())
            }
            Err((code, message)) => {
                let line = trf("Home Assistant could not make a change. {0}", &[&message]);
                if self.assistant.activity.front() != Some(&line) {
                    self.remember_command(line);
                }
                (
                    recovery,
                    json!({"ok":false,"code":code,"message":message}).to_string(),
                )
            }
        }
    }

    fn run_remote(
        &mut self,
        command: Command,
        port: Option<&mut dyn Port>,
        now: Instant,
        recovery: &mut Vec<Event>,
    ) -> Result<(Vec<Event>, Option<String>), Refusal> {
        let entry = self
            .mark
            .as_ref()
            .and_then(|mark| self.config.accounts.home_assistant.get(mark))
            .ok_or_else(refused)?;
        if !entry.on || self.standing_by || self.asleep || self.config.service.safe_mode {
            return Err(refused());
        }
        let access = &entry.access;
        let control = access.control && !self.config.service.maintenance;
        let mut reached = self.sources(&self.config);
        self.checked(&self.config, &mut reached, None, None)?;
        self.assistant
            .last
            .retain(|_, at| now.saturating_duration_since(*at) < Duration::from_secs(1));
        match command {
            Command::LoadProfile { profile, .. }
                if control && access.profiles.contains(&profile) =>
            {
                if !self.running().profiles || self.config.play.profiles.automatic {
                    return Err(refused());
                }
                let waiting = |target: &String| quadro_of(target).is_none();
                if !self.only_loads_on_quadros(profile)
                    && (!self.ready_for_profile()
                        || self.fresh
                        || self.pending_profiles.iter().any(waiting)
                        || self
                            .reading
                            .0
                            .as_ref()
                            .is_none_or(|status| status.alarms_now.any())
                        || port.is_none())
                {
                    return Err((
                        "not-settled",
                        tr("Wait for the OCTO to settle and check its alarms and settings."),
                    ));
                }
                self.assistant
                    .loads
                    .retain(|at| now.saturating_duration_since(*at) < Duration::from_secs(3600));
                if self.assistant.loads.len() >= 30
                    || self
                        .assistant
                        .loads
                        .iter()
                        .filter(|&&at| now.saturating_duration_since(at) < Duration::from_secs(60))
                        .count()
                        >= 4
                {
                    return Err(limit());
                }
                let next = self.plan_profile(&self.config, profile, &mut reached)?;
                self.check_poweradjust(&self.config, next.as_ref(), None)
                    .map_err(|message| ("not-allowed", message))?;
                self.checked(&self.config, &mut reached, next.as_ref(), None)?;
                let item = self.config.play.profiles.profiles[usize::from(profile) - 1].clone();
                let mut events = Vec::new();
                self.assistant.loads.push_back(now);
                if self.active_profile != profile {
                    if let Some(next) = next {
                        let port = port.ok_or_else(unavailable)?;
                        if self.device.as_ref().ok_or_else(unavailable)?.settings != next {
                            self.look_before_switching(port, false, recovery)
                                .map_err(|message| ("write-failed", message))?;
                            self.raise_before_write(&next, port);
                            let device = self.device.as_mut().ok_or_else(unavailable)?;
                            let unsaved = Self::unsaved_before(device, &next);
                            match Self::write_settings(
                                device,
                                port,
                                next,
                                Keeping::Tried(&self.events),
                            ) {
                                Ok(changed) => events.extend(changed),
                                Err(error) => {
                                    return Err((
                                        "write-failed",
                                        error.recover(self, port, None, recovery),
                                    ));
                                }
                            }
                            device.owe_save(now);
                            self.keep_last();
                            events.extend(self.note_replaced(unsaved));
                        }
                    }
                    self.start_profile = None;
                    self.active_profile = profile;
                    self.pending_profiles.clear();
                    let place = events.len();
                    for deed in item.actions {
                        match deed {
                            Deed::ShowPage { page } => events.push(Event::ShowPage {
                                page,
                                desktop: false,
                            }),
                            Deed::DesktopPage { page } => events.push(Event::ShowPage {
                                page,
                                desktop: true,
                            }),
                            Deed::DeviceProfile { serial, .. } if quadro_of(&serial).is_some() => {
                                if let Err(message) = self.load_on_quadro(&serial) {
                                    let name = in_quotes(&item.name);
                                    self.events.note(&trf("{0}: {1}", &[&name, &message]));
                                }
                            }
                            _ => {}
                        }
                    }
                    events.insert(place, self.global_profiles_event());
                }
                Ok((
                    events,
                    Some(trf("Home Assistant chose global profile {0}.", &[&profile])),
                ))
            }
            Command::SetInput { id, value, .. } if control => {
                let key = id
                    .strip_prefix("host/input/")
                    .filter(|id| access.inputs.contains(*id))
                    .ok_or_else(refused)?;
                let input = self
                    .config
                    .play
                    .inputs
                    .iter()
                    .find(|input| input.id == key && input.active)
                    .ok_or_else(refused)?;
                if self.assistant.last.contains_key(&id) {
                    return Err(limit());
                }
                if !value.is_finite() {
                    return Err(("out-of-range", tr("The input value is outside its limits.")));
                }
                let message = trf(
                    "Home Assistant set {0} to {1}.",
                    &[&input.name, &input.fitted(value)],
                );
                self.set_input(key, value, now)
                    .map_err(|message| ("not-allowed", message))?;
                self.assistant.last.insert(id, now);
                Ok((vec![self.inputs_event()], Some(message)))
            }
            Command::FeedValue { values, .. } if access.values && !values.is_empty() => {
                for (id, Reading { unit, value }) in &values {
                    let key = id.strip_prefix("host/remote/").ok_or_else(refused)?;
                    let source = access
                        .sources
                        .iter()
                        .find(|s| s.id == key && s.valid())
                        .ok_or_else(refused)?;
                    if self.assistant.last.contains_key(id) {
                        return Err(limit());
                    }
                    if source.unit != *unit {
                        return Err((
                            "wrong-unit",
                            tr("The unit does not match the value in Coldplate."),
                        ));
                    }
                    if !source.accepts(*value) {
                        return Err(("out-of-range", tr("The reading is outside its limits.")));
                    }
                }
                for (id, reading) in values {
                    self.assistant.readings.insert(
                        id["host/remote/".len()..].to_owned(),
                        ((reading.value * 100.0).round() as i64, now),
                    );
                    self.assistant.last.insert(id, now);
                }
                Ok((Vec::new(), None))
            }
            _ => Err(refused()),
        }
    }
}

impl Reached {
    pub(super) fn blocks(&self, id: &str) -> bool {
        self.reads(id)
    }

    pub(super) fn order(&self, sensors: &[VirtualSensor]) -> Vec<usize> {
        let ids: Vec<String> = sensors.iter().map(VirtualSensor::host_id).collect();
        let (mut waiting, mut order): (Vec<usize>, Vec<usize>) =
            (0..sensors.len()).partition(|&index| self.hosts.contains(&ids[index]));
        while let Some(next) = waiting.iter().position(|&index| {
            sensors[index].graph.sources().all(|id| {
                id.strip_prefix("host/")
                    .is_none_or(|id| waiting.iter().all(|&other| ids[other] != id))
            })
        }) {
            order.push(waiting.remove(next));
        }
        order.extend(waiting);
        order
    }

    /// Whether a value worked out before now has lost a Home Assistant value it
    /// came from, also through virtual sensors and other output actions.
    pub(super) fn lost(
        &self,
        play: &crate::config::Automation,
        sensors_run: bool,
        graph: &Graph,
        read: &dyn Fn(&str) -> Option<f64>,
    ) -> bool {
        let mut seen = HashSet::new();
        let mut next: Vec<&str> = graph.sources().collect();
        while let Some(id) = next.pop() {
            if !self.reads(id) || !seen.insert(id) {
                continue;
            }
            let own = id.strip_prefix("host/").unwrap_or_default();
            let sensor = play.sensors.iter().find(|sensor| sensor.host_id() == own);
            let action = play.actions.iter().find(|action| action.host_id() == own);
            let (runs, graph) = match (sensor, action) {
                (Some(sensor), _) => (sensors_run && sensor.active, &sensor.graph),
                (_, Some(action)) => (action.active, &action.graph),
                _ if read(id).is_some() => continue,
                _ => return true,
            };
            if !runs {
                return true;
            }
            next.extend(graph.sources());
        }
        false
    }

    pub(super) fn missing(&self, graph: &Graph, read: &dyn Fn(&str) -> Option<f64>) -> bool {
        graph
            .sources()
            .any(|id| self.reads(id) && read(id).is_none())
    }
}
