use std::time::{Duration, Instant};

use coldplate_ipc::aquaero::{Mode, PointField, Snapshot, control_id};
use coldplate_ipc::i18n::tr;
use coldplate_ipc::{Request, SettingChange, hex};
use coldplate_proto::aquaero::{
    Model, NO_SOURCE, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, SOURCE_COUNT, STRUCTURE_VERSION,
    Setting, Settings, SettingsError, Status,
};

use super::aquaero_names::Names;

type Temperatures = [Option<i16>; SOURCE_COUNT];

const SAVED_AFTER: Duration = Duration::from_secs(4);
const NO_TEMPERATURE: i16 = i16::MAX;

/// The settings of one made-up aquaero, kept as its report.
pub(super) struct Unit {
    status: Status,
    settings: Settings,
    pub shown: Snapshot,
    previous: Option<Settings>,
    /// The settings before the first change that is not saved, and the time of the last one.
    unsaved: Option<(Settings, Instant)>,
    read: Option<u32>,
    names: Names,
}

/// What an aquaero holds in a place for an alarm that was never used.
fn alarm_start(name: &str) -> Option<i32> {
    let (place, field) = name.split_once('.')?;
    let kind = place.trim_end_matches(|c: char| c.is_ascii_digit());
    match (kind.strip_suffix("-alarm")?, field) {
        (_, "warning-level") => Some(1),
        (_, "alarm-level") | ("pump", "level") => Some(2),
        ("temperature", "warning") => Some(4000),
        ("temperature", "alarm") => Some(5000),
        ("flow", "warning") => Some(300),
        ("flow", "alarm") => Some(200),
        ("fill", "warning") => Some(5000),
        ("fill", "alarm") => Some(3000),
        _ => None,
    }
}

fn blank() -> Settings {
    let mut report = vec![0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
    let empty = Settings::from_report(&report).expect("a report of the right length");
    let start = |setting: Setting| {
        let name = setting.to_string();
        if name.ends_with("maximum-power") || name.ends_with("on-above") {
            Some((setting, 10_000))
        } else if name.starts_with("fan-alarm") && !name.ends_with("level") {
            Some((setting, 3))
        } else if name.contains("-alarm") && name.ends_with(".enabled") {
            Some((setting, 0))
        } else if let Some(value) = alarm_start(&name) {
            Some((setting, value))
        } else {
            let none = i32::from(NO_SOURCE);
            setting
                .accepts(Model::Aquaero6, none)
                .then_some((setting, none))
        }
    };
    let changes: Vec<_> = Setting::all().filter_map(start).collect();
    empty
        .with_changes(Model::Aquaero6, &changes)
        .expect("demo settings within their limits")
}

/// Lays the fans and controllers of `shown` over `settings`, at the places the protocol page names.
fn stored(settings: &Settings, shown: &Snapshot) -> Settings {
    let mut report = settings.as_report().to_vec();
    let mut put = |at: usize, value: u16| {
        report[at..at + 2].copy_from_slice(&value.to_be_bytes());
    };
    let temperature = |value: Option<i16>| value.unwrap_or(NO_TEMPERATURE).cast_unsigned();
    let mut bytes = Vec::new();
    for (index, output) in shown.outputs.iter().enumerate() {
        let at = 0x20C + 20 * index;
        put(at, output.min_rpm);
        put(at + 2, output.max_rpm);
        put(at + 4, output.min_power);
        put(at + 6, output.max_power);
        put(at + 8, output.boost_power);
        put(at + 0x0A, output.boost_seconds);
        put(at + 0x10, control_id(output.control));
        put(at + 0x12, output.fuse_ma);
        let mode = match output.mode {
            Mode::Power => 0,
            Mode::Speed => 1,
            Mode::Pwm => 2,
            Mode::Unknown(byte) => byte,
        };
        bytes.extend([(at + 0x0E, output.flags), (at + 0x0F, mode)]);
    }
    if let Some(bank) = shown.controllers.as_deref() {
        for (index, control) in bank.aquabus.iter().flatten().enumerate() {
            put(0x25C + 20 * index + 0x10, control_id(*control));
        }
        for (index, fan) in bank.aquabus_fans.iter().flatten().enumerate() {
            let at = 0x25C + 20 * index;
            put(at + 4, fan.min_power);
            put(at + 6, fan.max_power);
            bytes.push((at + 0x0F, fan.mode));
        }
        for (index, source) in bank.two_point.iter().enumerate() {
            put(0x4FC + 6 * index, *source);
        }
        for (index, power) in bank.presets.iter().enumerate() {
            put(0x55C + 2 * index, *power);
        }
        for (index, pid) in bank.targets.iter().enumerate() {
            put(0x59C + 16 * index, pid.source);
            put(0x59E + 16 * index, temperature(pid.target));
        }
        for (index, curve) in bank.curves.iter().enumerate() {
            let at = 0x61C + 68 * index;
            put(at, curve.source);
            put(at + 2, temperature(curve.start));
            for (point, stored) in curve.points.iter().enumerate() {
                put(at + 4 + 2 * point, temperature(stored.temperature));
                put(at + 36 + 2 * point, stored.power);
            }
        }
        for (index, sensor) in bank.software.iter().enumerate() {
            let at = 0x177 + 5 * index;
            put(at + 1, temperature(sensor.fallback));
            put(at + 3, sensor.timeout);
            bytes.push((at, sensor.state));
        }
    }
    for (at, byte) in bytes {
        report[at] = byte;
    }
    Settings::from_report(&report).expect("a report of the same length")
}

fn listed(changes: &[SettingChange]) -> Result<Vec<(Setting, i32)>, String> {
    changes
        .iter()
        .map(|change| {
            let setting: Setting = change.name.parse().map_err(|e| format!("{e}"))?;
            Ok((setting, change.value))
        })
        .collect()
}

fn single(name: String, value: i32) -> Result<Vec<(Setting, i32)>, String> {
    listed(&[SettingChange { name, value }])
}

impl Unit {
    pub fn new(status: Status, made_up: impl FnOnce(&mut Snapshot)) -> Self {
        let settings = blank().with_changes(
            Model::Aquaero6,
            &[
                ("virtual1.source1", 0),
                ("virtual1.source2", 0x0A),
                ("virtual1.mode", 3),
            ]
            .map(|(name, value)| (name.parse().expect("a setting"), value)),
        );
        let settings = settings.expect("demo settings within their limits");
        let mut shown = Snapshot::read(status.into(), &settings).expect("a known layout");
        made_up(&mut shown);
        let settings = stored(&settings, &shown);
        let shown = Snapshot::read(status.into(), &settings).expect("a known layout");
        Self {
            status,
            settings,
            shown,
            previous: None,
            unsaved: None,
            read: None,
            names: Names::default(),
        }
    }

    pub fn forget_reading(&mut self) {
        self.read = None;
    }

    fn snapshot(&self, writable: bool) -> Snapshot {
        let mut shown = self.shown.clone();
        shown.writable = writable;
        if writable {
            let previous = self.previous.as_ref();
            shown.previous_report = previous.map(|before| hex::encode(before.as_report()));
        }
        shown
    }

    fn store(&mut self, after: Settings) -> Result<(), String> {
        let mut shown = Snapshot::read(self.status.into(), &after)?;
        shown.temperatures = self.shown.temperatures;
        shown.sources = self.shown.sources;
        shown.virtual_sources = self.shown.virtual_sources;
        shown.amplifier_sources = self.shown.amplifier_sources;
        let before = std::mem::replace(&mut self.settings, after);
        let first = self
            .unsaved
            .take()
            .filter(|(_, at)| at.elapsed() < SAVED_AFTER)
            .map_or(before, |(first, _)| first);
        self.previous = Some(first.clone());
        self.unsaved = Some((first, Instant::now()));
        self.shown = shown;
        Ok(())
    }

    fn apply(&mut self, changes: &[(Setting, i32)]) -> Result<(), String> {
        let model = self.status.writable_model().map_err(|e| e.to_string())?;
        let undo = self.previous.clone().filter(|previous| {
            let back = self.settings.differences(previous);
            back.len() == changes.len() && back.iter().all(|change| changes.contains(change))
        });
        let undoes = undo.is_some();
        let after = match undo {
            Some(before) => before,
            None => self
                .settings
                .with_changes(model, changes)
                .map_err(|e| e.to_string())?,
        };
        if after == self.settings {
            return Ok(());
        }
        let missing = |source: &u16| self.shown.source_reading(*source).is_none();
        if self.settings.sources_needed(&after).iter().any(missing) {
            return Err(SettingsError::TargetMissing.to_string());
        }
        if undoes {
            self.unsaved = None;
        }
        self.store(after)?;
        if undoes {
            self.unsaved = None;
        }
        Ok(())
    }

    /// A change of one kind, as the web page and an older window send it. `change` returns the
    /// settings after it and puts what undoes it into the second snapshot.
    fn older(
        &mut self,
        change: impl FnOnce(&mut Snapshot, &mut Snapshot) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut after = self.shown.clone();
        after.writable = true;
        let mut undo = Snapshot::read(self.status.into(), &self.settings)?;
        change(&mut after, &mut undo)?;
        self.store(stored(&self.settings, &after))?;
        self.shown = Snapshot {
            outputs: self.shown.outputs,
            controllers: self.shown.controllers.clone(),
            report: self.shown.report.clone(),
            temperatures: self.shown.temperatures,
            sources: self.shown.sources,
            virtual_sources: self.shown.virtual_sources,
            amplifier_sources: self.shown.amplifier_sources,
            ..undo
        };
        Ok(())
    }

    fn change(&mut self, request: Request) -> Result<(), String> {
        match request {
            Request::ApplyAquaeroSettings { changes, .. } => self.apply(&listed(&changes)?),
            Request::SetAquaeroMode { edit, .. } => {
                self.shown_writable().check_mode(edit)?;
                let undo = coldplate_ipc::aquaero::ModeChange {
                    pwm: !edit.change.pwm,
                    ..edit.change
                };
                let mode = if edit.change.pwm { 2 } else { 0 };
                self.apply(&single(format!("fan{}.control", undo.output), mode)?)?;
                self.shown.previous = Some(undo);
                Ok(())
            }
            Request::SetAquaeroPreset { edit, .. } => {
                let shown = self.shown_writable();
                shown.check_preset(edit)?;
                let bank = shown.controllers.as_deref();
                let number = edit.change.preset;
                let before = bank.map(|bank| bank.presets[usize::from(number) - 1]);
                let after = i32::from(edit.change.hundredths);
                self.apply(&single(format!("preset{number}.power"), after)?)?;
                self.shown.previous_preset =
                    before.map(|hundredths| coldplate_ipc::aquaero::PresetChange {
                        hundredths,
                        ..edit.change
                    });
                Ok(())
            }
            Request::SetAquaeroSharedPreset { edit, .. } => self.older(|after, undo| {
                after.check_shared_preset(edit)?;
                undo.previous_shared_preset = Some(after.apply_shared_preset(edit.change)?);
                Ok(())
            }),
            Request::SetAquaeroAssignment { edit, .. } => self.older(|after, undo| {
                undo.previous_assignment = Some(after.apply_assignment(edit)?);
                Ok(())
            }),
            Request::SetAquaeroSharedAssignment { edit, .. } => self.older(|after, undo| {
                undo.previous_shared_assignment = Some(after.apply_shared_assignment(edit)?);
                Ok(())
            }),
            Request::SetAquaeroController { edit, .. } => self.older(|after, undo| {
                undo.previous_controller = Some(after.apply_controller(edit)?);
                Ok(())
            }),
            Request::SetAquaeroSoftware { edit, .. } => self.older(|after, undo| {
                undo.previous_software = Some(after.apply_software(edit)?);
                Ok(())
            }),
            Request::SetAquaeroStart { edit, .. } => self.older(|after, undo| {
                undo.previous_start = Some(after.apply_start(edit)?);
                Ok(())
            }),
            Request::SetAquaeroSource { edit, .. } => self.older(|after, undo| {
                undo.previous_source = Some(after.apply_source(edit)?);
                Ok(())
            }),
            Request::SetAquaeroTarget { edit, .. } => self.older(|after, undo| {
                undo.previous_target = Some(after.apply_target(edit)?);
                Ok(())
            }),
            Request::SetAquaeroSharedTarget { edit, .. } => self.older(|after, undo| {
                undo.previous_shared_target = Some(after.apply_shared_target(edit)?);
                Ok(())
            }),
            Request::SetAquaeroPoint { edit, .. } => self.older(|after, undo| {
                undo.previous_point = Some(after.apply_point(edit)?);
                Ok(())
            }),
            Request::SetAquaeroPointTemperature { edit, .. } => self.older(|after, undo| {
                undo.previous_point_temperature = Some(after.apply_point_temperature(edit)?);
                Ok(())
            }),
            Request::SetAquaeroSharedPoint { edit, .. } => self.older(|after, undo| {
                let back = after.apply_shared_point(PointField::Output, edit)?;
                undo.previous_shared_point = Some(back);
                Ok(())
            }),
            Request::SetAquaeroSharedPointTemperature { edit, .. } => self.older(|after, undo| {
                let back = after.apply_shared_point(PointField::Temperature, edit)?;
                undo.previous_shared_point_temperature = Some(back);
                Ok(())
            }),
            Request::WriteAquaeroNames { names, .. } => self.names.write(&names),
            _ => Ok(()),
        }
    }

    fn shown_writable(&self) -> Snapshot {
        self.snapshot(true)
    }

    pub fn answer(&mut self, request: Request, writable: bool) -> Result<Snapshot, String> {
        let Some(asked) = asked(&request) else {
            return Err(tr("Read the aquaero settings again."));
        };
        let names = matches!(
            request,
            Request::ReadAquaeroNames { .. } | Request::WriteAquaeroNames { .. }
        );
        let read = self.read.take();
        if let Some(reviewed) = asked.reviewed {
            if !writable {
                return Err(tr("Coldplate can only read these aquaero settings."));
            }
            if read != Some(reviewed) {
                return Err(tr("Read the aquaero settings again."));
            }
            self.change(request)?;
        }
        self.read = Some(asked.query);
        let mut shown = self.snapshot(writable);
        shown.names = names.then(|| Box::new(self.names.shown()));
        Ok(shown)
    }

    pub fn feel(&mut self, temperatures: Temperatures) {
        self.shown.set_sources(temperatures);
    }
}

pub(super) struct Asked {
    pub serial: String,
    pub query: u32,
    /// The reading a change starts from.
    pub reviewed: Option<u32>,
}

/// What a request about the settings of an aquaero names, or `None` for another request.
pub(super) fn asked(request: &Request) -> Option<Asked> {
    let (serial, query, reviewed) = match request {
        Request::ReadAquaeroSettings { serial, query }
        | Request::ReadAquaeroNames { serial, query } => (serial, query, None),
        Request::ApplyAquaeroSettings {
            serial,
            query,
            read,
            ..
        }
        | Request::WriteAquaeroNames {
            serial,
            query,
            read,
            ..
        } => (serial, query, Some(*read)),
        Request::SetAquaeroMode {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroAssignment {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroSharedAssignment {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroController {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroSharedPoint {
            serial,
            query,
            edit,
        }
        | Request::SetAquaeroSharedPointTemperature {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroPoint {
            serial,
            query,
            edit,
        }
        | Request::SetAquaeroPointTemperature {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroTarget {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroSharedTarget {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroPreset {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroSharedPreset {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroSoftware {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroStart {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        Request::SetAquaeroSource {
            serial,
            query,
            edit,
        } => (serial, query, Some(edit.review)),
        _ => return None,
    };
    Some(Asked {
        serial: serial.clone(),
        query: *query,
        reviewed,
    })
}
