use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::trf;
use coldplate_ipc::play::{finely, from_fine};
use coldplate_ipc::values::{self, Source};
use coldplate_ipc::{Event, Modules, OutputAction, Sample, SensorScaling, Unit, hex};
use coldplate_proto::octo::{
    Fan, NameSlot, SOFTWARE_SENSOR_LIMIT, STATUS_FIRMWARE_OFFSET as FIRMWARE_OFFSET,
    STATUS_REPORT_ID, STATUS_REPORT_LEN, Setting, Settings, SoftwareSensor, SoftwareSensorValue,
    Status, Temperature,
};
use coldplate_proto::versions::{self, Look, OCTO_OVERRIDE_FROM};

use super::assistant::Reached;
use super::exports::Column;
use super::scheduling::Chosen;
use super::{
    DeviceError, Port, SHUTDOWN_GUARD, SLEEP_GAP, SOFTWARE_SOURCE_FIRST, Session, exports, lend,
    loops,
};
use crate::play::Runtime;

const HISTORY_LEN: usize = 900;
const PRUNE_INTERVAL: u64 = 180;
pub(super) const MAINTENANCE_HOLD: u64 = 60;
const OCTO_HOLDS_VALUES: Duration = Duration::from_millis(15_500);
const VIRTUAL_LIMIT: f64 = 9.0e15;
const HOTKEY_SHOWN: Duration = Duration::from_secs(2);

fn exact(fine: &BTreeMap<String, i64>, id: &str, read: Option<f64>) -> Option<f64> {
    let read = read?;
    let fine = id
        .strip_prefix("host/input/")
        .and_then(|input| fine.get(input));
    Some(fine.copied().map_or(read, from_fine))
}

pub(super) fn software_sensor_value(
    hundredths: i64,
    unit: Unit,
    scaling: SensorScaling,
) -> Option<SoftwareSensorValue> {
    let value = values::to_held_unit(
        hundredths as f64 / 100.0 * scaling.scale + scaling.offset,
        unit,
    );
    if value.is_nan() {
        return None;
    }
    let shifted = value * 10f64.powi(i32::from(values::places_sent(unit)));
    let cut = (shifted + shifted.signum() * 1e-6).trunc();
    let limit = f64::from(SOFTWARE_SENSOR_LIMIT);
    let raw = cut.clamp(-limit, limit) as i16;
    Some(match values::held_unit(unit) {
        Unit::Celsius => SoftwareSensorValue::Temperature(Temperature(raw)),
        Unit::Percent => SoftwareSensorValue::Percent(raw),
        Unit::Rpm => SoftwareSensorValue::Rpm(raw),
        Unit::LitrePerHour => SoftwareSensorValue::Flow(raw),
        Unit::Watt => SoftwareSensorValue::Watts(raw),
        _ => SoftwareSensorValue::Number(raw),
    })
}

fn followed_software_sensors(settings: &Settings) -> [bool; SoftwareSensor::COUNT] {
    let mut followed = [false; SoftwareSensor::COUNT];
    for fan in Fan::all() {
        let source = settings.get(Setting::Source(fan));
        if let Some(sensor) = source
            .checked_sub(SOFTWARE_SOURCE_FIRST)
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| followed.get_mut(index))
        {
            *sensor = true;
        }
    }
    followed
}

fn hundredths(value: f64) -> Option<i64> {
    let hundredths = (value * 100.0).round();
    (hundredths.abs() < VIRTUAL_LIMIT).then_some(hundredths as i64)
}

impl Session {
    fn alarm_level(status: &Status) -> i32 {
        if status.alarms_now.any() {
            2
        } else {
            i32::from(status.alarms_seen.any())
        }
    }

    pub(crate) fn keep_latest_status(
        &mut self,
        latest: &mut Option<Vec<u8>>,
        report: Vec<u8>,
    ) -> Result<(), DeviceError> {
        if let Some(older) = latest.replace(report) {
            self.hear_status(&older)?;
        }
        Ok(())
    }

    fn hear_status(&mut self, raw: &[u8]) -> Result<bool, DeviceError> {
        let look = versions::look(raw, STATUS_REPORT_ID, FIRMWARE_OFFSET, STATUS_REPORT_LEN);
        match self.listening.firmware.hear(look) {
            Some(Err(not)) => Err(DeviceError::NotRunning(not)),
            None => Ok(look == Look::NotAStatus),
            Some(Ok(_)) => Ok(true),
        }
    }

    pub fn sample(
        &mut self,
        time: u64,
        report: Option<&[u8]>,
        measured: Vec<Option<i64>>,
        port: Option<&mut dyn Port>,
    ) -> Result<Vec<Event>, DeviceError> {
        self.quadro_packets.clear();
        self.quadro_override_packets.clear();
        self.aquaero_packets.clear();
        let mut port = port;
        let now = Instant::now();
        if let Some(raw) = report
            && !self.hear_status(raw)?
        {
            return Ok(Vec::new());
        }
        self.remember_start(time);
        let mut status = report.and_then(|report| Status::parse(report).ok());
        let units = status
            .as_mut()
            .map(|status| self.units_held(status, now))
            .unwrap_or_default();
        let failures = self.doer.failures();
        self.note_failures(failures, coldplate_ipc::sandbox::host_closed());

        let mut host = measured;
        host.resize(self.hardware.len(), None);
        self.push_state_values(&mut host, &status);
        let last = self.follow_clock(time);
        self.push_service_values(&mut host, time);
        let running = self.running();

        let watched = self.watch_status(&mut port, &status, now)?;
        let reached = self.remote_sample(&mut host, Instant::now());
        let unsafe_link = self.assistant.problem.is_some();
        let first_input = host.len();
        let inputs = self.push_inputs(&mut host, running);
        self.fine_inputs = if running.inputs {
            self.fine_now()
        } else {
            BTreeMap::new()
        };

        self.push_automation(&mut host, &status, &reached, running, now);
        let first_virtual = host.len();
        self.bring_last_virtual_values(&mut host, first_virtual, &reached);
        let processes = self.processes_for(running);
        let mut stored_changed = self.work_out_virtual_sensors(
            &mut host,
            first_virtual,
            &status,
            &reached,
            &processes,
            running,
        );
        let device_host = if running.virtual_sensors {
            std::borrow::Cow::Borrowed(&host)
        } else {
            let mut frozen = host.clone();
            frozen[first_virtual..].fill(None);
            std::borrow::Cow::Owned(frozen)
        };

        self.follow_loops(status.as_ref(), &device_host);
        self.prepare_device_feeds(status.as_ref(), &device_host);
        self.send_software_sensor_values(
            &mut port,
            &device_host,
            &status,
            &reached,
            unsafe_link,
            now,
        )?;
        self.send_overrides(
            &mut port,
            &status,
            &device_host,
            running,
            first_input,
            &inputs,
            unsafe_link,
            &reached,
        )?;
        let exports_changed = self.record(time, status.as_ref(), &host);

        self.reading = (status.clone(), host.clone());
        let mut events = watched;
        events.extend(self.tell_reset_preview());
        events.extend(self.retry_octo(now));
        events.extend(self.deliveries());
        if exports_changed {
            events.push(self.exports_event());
        }
        let profiles_before = self.profile_status();
        events.extend(self.load_start_profile(running, &mut port, now));
        self.note_reads(&status, &host);
        if running.outputs {
            events.extend(self.run_output_actions(
                time,
                &status,
                &host,
                &reached,
                unsafe_link,
                &processes,
                &mut stored_changed,
                &mut port,
                now,
            ));
        }
        if running.profiles {
            events.extend(self.follow_rules(
                time,
                &status,
                &host,
                &reached,
                unsafe_link,
                &processes,
                &mut port,
                now,
            ));
        }
        if running.profiles
            && status.is_some()
            && let Some(port) = port
        {
            events.extend(self.pending_device_profiles(port, now));
        }
        self.tell_profile_status(profiles_before, &mut events);
        if last.is_some_and(|last| time != last.saturating_add(1)) {
            self.break_speed_runs();
        }
        self.sample_scales(status.as_ref(), now, &mut events);
        if let Some(read) = self.mark_read(status.as_ref(), now) {
            events.push(read);
        }
        self.save_state_when_due(time, stored_changed, now);
        self.keep_in_history(time, report, units, host, running, &mut events);
        self.tell_holds(&mut events);
        Ok(events)
    }

    fn remember_start(&mut self, time: u64) {
        if self.started.is_none() {
            self.started = Some(time);
            self.running_from = Some(time);
            self.awake_from = Some(time);
            let hold = self.config.service.wake_hold;
            self.alerts_from = Some(time + u64::from(hold));
            if hold > 0 {
                // i18n: a line of the event log; {0} is a number of seconds
                self.events.note(&trf(
                    "Output actions that alert wait {0} s after the service started.",
                    &[&hold],
                ));
            }
        }
    }

    fn push_state_values(&self, host: &mut Vec<Option<i64>>, status: &Option<Status>) {
        let alarm = status
            .as_ref()
            .map(|status| i64::from(Self::alarm_level(status)) * 100);
        host.push(alarm.filter(|_| self.device.is_some()));
        let profile = self
            .device
            .as_ref()
            .map(|device| i64::from(device.settings.get(Setting::ActiveProfile)) * 100);
        host.push(profile);
        host.push(Some(if self.active_profile == 0 {
            -100
        } else {
            i64::from(self.active_profile) * 100
        }));
    }

    fn follow_clock(&mut self, time: u64) -> Option<u64> {
        let last = self.history.back().map(|last| last.time);
        let slept = last.is_some_and(|last| time > last + SLEEP_GAP);
        if self.asleep && slept {
            self.asleep = false;
            self.woke = true;
        }
        if let Some(last) = last
            && (slept || time <= last)
        {
            self.clear_readings();
            let follow = |at: u64| (at + time).saturating_sub(last + 1);
            self.alerts_from = self.alerts_from.map(follow);
            self.hold_until = self.hold_until.map(follow);
            if time <= last {
                self.running_from = self.running_from.map(follow);
                self.awake_from = self.awake_from.map(follow);
            }
        }
        if std::mem::take(&mut self.hold_from_next) {
            self.hold_until = Some(time + MAINTENANCE_HOLD);
        }
        if std::mem::take(&mut self.woke) {
            self.alerts_from = Some(time + u64::from(self.config.service.wake_hold));
            self.awake_from = Some(time);
            self.runtime.sensors_slept(&self.config.play);
        }
        last
    }

    fn push_service_values(&self, host: &mut Vec<Option<i64>>, time: u64) {
        let seconds_since = |from: Option<u64>| {
            from.map(|from| {
                i64::try_from(time.saturating_sub(from)).unwrap_or(i64::MAX / 100) * 100
            })
        };
        host.push(seconds_since(self.running_from));
        host.push(seconds_since(self.awake_from));
        host.push(Some(if self.device.is_some() { 100 } else { 0 }));
    }

    fn push_inputs(&self, host: &mut Vec<Option<i64>>, running: Modules) -> Vec<Option<i64>> {
        let inputs: Vec<Option<i64>> = self
            .config
            .play
            .inputs
            .iter()
            .zip(&self.input_values)
            .map(|(input, value)| input.active.then_some((value * 100.0).round() as i64))
            .collect();
        if running.inputs {
            host.extend(&inputs);
        } else {
            host.extend(inputs.iter().map(|_| None));
        }
        inputs
    }

    /// An output action reads what its graph gave the second before, a hotkey 1
    /// for a moment after it was pressed. What came from Home Assistant is gone
    /// at once when that is gone.
    fn push_automation(
        &mut self,
        host: &mut Vec<Option<i64>>,
        status: &Option<Status>,
        reached: &Reached,
        running: Modules,
        now: Instant,
    ) {
        let play = &self.config.play;
        self.output_last.resize(play.actions.len(), None);
        let known = &host[..];
        let read = |id: &str| {
            let value = Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                .and_then(|source| source.read(status.as_ref(), known));
            exact(&self.fine_inputs, id, value)
        };
        let shown = |(action, last): (&OutputAction, &Option<i64>)| {
            let runs = running.outputs && action.active;
            last.filter(|_| {
                runs && !reached.lost(play, running.virtual_sensors, &action.graph, &read)
            })
        };
        let outputs: Vec<_> = play
            .actions
            .iter()
            .zip(&self.output_last)
            .map(shown)
            .collect();
        host.extend(outputs);
        self.hotkeys_pressed
            .retain(|_, at| now.saturating_duration_since(*at) < HOTKEY_SHOWN);
        for hotkey in &play.hotkeys {
            let pressed = self.hotkeys_pressed.contains_key(&hotkey.reading);
            host.push(running.hotkeys.then_some(i64::from(pressed) * 100));
        }
    }

    fn keep_output_values(
        &mut self,
        status: &Option<Status>,
        host: &[Option<i64>],
        reached: &Reached,
    ) {
        let read = |id: &str| {
            let value = Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                .and_then(|source| source.read(status.as_ref(), host));
            exact(&self.fine_inputs, id, value)
        };
        let actions = self
            .config
            .play
            .actions
            .iter()
            .zip(self.runtime.action_values());
        self.output_last = actions
            .map(|(action, value)| {
                let value = value.filter(|_| !reached.missing(&action.graph, &read));
                value.and_then(hundredths)
            })
            .collect();
    }

    fn fine_now(&self) -> BTreeMap<String, i64> {
        self.config
            .play
            .inputs
            .iter()
            .zip(&self.input_values)
            .filter(|(input, _)| input.active && input.decimals > 2)
            .map(|(input, value)| (input.id.clone(), finely(*value)))
            .collect()
    }

    pub(super) fn keep_input_values(&mut self) {
        let mut changed = false;
        for (input, &value) in self.config.play.inputs.iter().zip(&self.input_values) {
            let stored = &mut self.state.stored.inputs;
            changed |= if input.restore {
                stored.insert(input.id.clone(), value) != Some(value)
            } else {
                stored.remove(&input.id).is_some()
            };
        }
        if changed {
            self.state.touch(Instant::now());
        }
    }

    fn bring_last_virtual_values(
        &mut self,
        host: &mut Vec<Option<i64>>,
        first_virtual: usize,
        reached: &Reached,
    ) {
        self.virtual_last
            .resize(self.config.play.sensors.len(), None);
        host.extend(self.virtual_last.iter().copied());
        for (index, sensor) in self.config.play.sensors.iter().enumerate() {
            if reached.blocks(&format!("host/{}", sensor.host_id())) {
                host[first_virtual + index] = None;
            }
        }
    }

    fn processes_for(&mut self, running: Modules) -> HashSet<String> {
        if (running.virtual_sensors || running.outputs || running.profiles)
            && Runtime::needs_processes(&self.config.play)
        {
            self.doer.processes()
        } else {
            HashSet::new()
        }
    }

    fn work_out_virtual_sensors(
        &mut self,
        host: &mut [Option<i64>],
        first_virtual: usize,
        status: &Option<Status>,
        reached: &Reached,
        processes: &HashSet<String>,
        running: Modules,
    ) -> bool {
        let mut stored_changed = false;
        for index in reached.order(&self.config.play.sensors) {
            let sensor = &self.config.play.sensors[index];
            let slot = first_virtual + index;
            if !running.virtual_sensors {
                continue;
            }
            if !sensor.active {
                host[slot] = None;
                continue;
            }
            let value = {
                let read = |id: &str| {
                    let value =
                        Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                            .and_then(|source| source.read(status.as_ref(), host));
                    exact(&self.fine_inputs, id, value)
                };
                if reached.missing(&sensor.graph, &read) {
                    host[slot] = None;
                    continue;
                }
                self.runtime.sensor(
                    index,
                    sensor,
                    &read,
                    processes,
                    &mut self.state.stored.blocks,
                    &mut stored_changed,
                )
            };
            let hundredths = value.and_then(hundredths);
            if let (Some(hundredths), true) = (hundredths, sensor.keep) {
                let kept = hundredths as f64 / 100.0;
                if self.state.stored.kept.get(&sensor.id) != Some(&kept) {
                    self.state.stored.kept.insert(sensor.id.clone(), kept);
                    stored_changed = true;
                }
            }
            host[slot] = hundredths;
        }
        self.virtual_last = host[first_virtual..].to_vec();
        stored_changed
    }

    pub(super) fn forget_other_sensors(&mut self, before: &[(String, String, Unit)]) {
        let sensors = &self.config.play.sensors;
        let stays = |id: &str| {
            before.iter().any(|(known, ..)| known == id)
                && sensors.iter().any(|sensor| sensor.id == id)
        };
        let stored = &mut self.state.stored;
        let held = stored.blocks.len() + stored.kept.len();
        stored.kept.retain(|id, _| stays(id));
        stored.blocks.retain(|key, _| {
            key.strip_prefix("sensor/")
                .and_then(|key| key.split_once('/'))
                .is_none_or(|(id, _)| stays(id))
        });
        if stored.blocks.len() + stored.kept.len() != held {
            self.state.touch(Instant::now());
        }
    }

    fn watch_status(
        &mut self,
        port: &mut Option<&mut dyn Port>,
        status: &Option<Status>,
        now: Instant,
    ) -> Result<Vec<Event>, DeviceError> {
        let mut watched = Vec::new();
        if let (Some(port), Some(status)) = (port.as_deref_mut(), status.as_ref()) {
            watched = self.watch_device(status, port, now)?;
            watched.extend(self.watch_forgetting(status, port, now));
        }
        if let (Some(status), true) = (status.as_ref(), port.is_some() && self.device.is_some()) {
            self.watch_taken(status);
        }
        Ok(watched)
    }

    fn awaiting_octo_reports(&self) -> bool {
        self.listening.pending() || self.restart_pending.is_some_and(|held| !held.settled())
    }

    fn pause_holding_temperatures(&mut self) {
        let Some(device) = self.device.as_ref() else {
            return;
        };
        let Some(held) = self.state.stored.held_sensors.get(&device.info.serial) else {
            return;
        };
        let mut warnings = Vec::new();
        for (&sensor, &leaders) in held {
            let outputs = Fan::all()
                .filter(|fan| leaders & (1 << fan.index()) != 0)
                .map(|fan| {
                    format!(
                        "{} ({} %)",
                        fan.number(),
                        device.settings.get(Setting::FallbackPower(fan)) as f64 / 100.0
                    )
                })
                .collect::<Vec<_>>();
            // i18n: {0} is a software sensor number, {1} lists outputs with their fallback power in brackets
            warnings.push(trf(
                "Updates to software sensor {0} are paused. After 15 seconds without a reading the OCTO uses fallback power. The outputs and fallback power at the last check were {1}.",
                &[&(sensor+1), &outputs.join(", ")],
            ));
        }
        if self.assistant.warnings != warnings {
            for warning in &warnings {
                self.events.note(warning);
            }
            self.assistant.warnings = warnings;
        }
    }

    fn send_software_sensor_values(
        &mut self,
        port: &mut Option<&mut dyn Port>,
        device_host: &[Option<i64>],
        status: &Option<Status>,
        reached: &Reached,
        unsafe_link: bool,
        now: Instant,
    ) -> Result<(), DeviceError> {
        self.listening.skipped_feed = self.awaiting_octo_reports();
        if self.listening.skipped_feed {
            self.pause_holding_temperatures();
            return Ok(());
        }
        let mut sent = [false; SoftwareSensor::COUNT];
        if let Some(port) = port.as_deref_mut()
            && self.feeds_software_sensors()
        {
            let mut values = self.software_sensor_values(device_host);
            if unsafe_link {
                for (value, id) in values.iter_mut().zip(&self.config.software_sensors) {
                    if id
                        .as_ref()
                        .is_some_and(|id| reached.blocks(&format!("host/{id}")))
                    {
                        *value = None;
                    }
                }
            }
            if let Some(status) = status.as_ref() {
                self.protect_sensors(reached, status, now, &mut values);
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "software sensor values, sent with each sample"
            )]
            port.send_software_sensors(&values)?;
            sent = values.map(|value| value.is_some());
            self.note_sent_units(&values, now);
        }
        self.sent_software = sent;
        Ok(())
    }

    fn note_sent_units(
        &mut self,
        values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
        now: Instant,
    ) {
        for (sensor, value) in SoftwareSensor::all().zip(values) {
            let Some(code) = value.map(SoftwareSensorValue::unit) else {
                continue;
            };
            let unit =
                values::feeding_unit(sensor, &self.host_sensors, &self.config.software_sensors)
                    .map(values::held_unit)
                    .filter(|unit| values::code_sent(*unit) == code)
                    .or_else(|| values::unit_held(code));
            let last = &mut self.sent_units[sensor.index()];
            last.held = unit.filter(|unit| last.sent.is_some_and(|(sent, _)| sent == *unit));
            last.sent = unit.map(|unit| (unit, now));
        }
    }

    fn units_held(&mut self, status: &mut Status, now: Instant) -> Vec<(usize, Unit)> {
        let mut units = Vec::new();
        let chosen = self.software_units();
        for (sensor, chosen) in SoftwareSensor::all().zip(chosen) {
            let index = sensor.index();
            let last = &mut self.sent_units[index];
            let Some((_, at)) = last.sent else {
                continue;
            };
            if now.saturating_duration_since(at) > OCTO_HOLDS_VALUES {
                *last = Default::default();
                continue;
            }
            let code = &mut status.software_units[index];
            if let Some(unit) = last.held
                && *code != values::unit_code(unit)
            {
                *code = values::unit_code(unit);
                units.push((sensor.number(), unit));
            }
            let fed = self.config.software_sensors[index].as_ref().and(chosen);
            if fed.map(values::unit_code) != Some(*code) {
                status.software_sensors[index] = None;
            }
        }
        units
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "a step of a sample takes what the steps before it worked out"
    )]
    fn send_overrides(
        &mut self,
        port: &mut Option<&mut dyn Port>,
        status: &Option<Status>,
        device_host: &[Option<i64>],
        running: Modules,
        first_input: usize,
        inputs: &[Option<i64>],
        unsafe_link: bool,
        reached: &Reached,
    ) -> Result<(), DeviceError> {
        if let (Some(port), Some(status), true) =
            (port.as_deref_mut(), status.as_ref(), self.device.is_some())
        {
            let held = status.overrides();
            let wanted = {
                let mut seen = std::borrow::Cow::Borrowed(device_host);
                if !running.inputs {
                    seen.to_mut()[first_input..first_input + inputs.len()].copy_from_slice(inputs);
                }
                let read = |id: &str| {
                    if unsafe_link && reached.blocks(id) {
                        return None;
                    }
                    Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                        .and_then(|source| source.read(Some(status), &seen))
                };
                if self.awaiting_octo_reports() {
                    let mut fallback = held;
                    let missing = |id: &str| !id.is_empty() && read(id).is_none();
                    for (channel, link) in fallback.iter_mut().zip(&self.config.play.overrides) {
                        if link.linked {
                            if missing(&link.input_source) {
                                channel.input_offset = 0;
                            }
                            if missing(&link.output_source) {
                                channel.output_offset = 0;
                            }
                            if missing(&link.scale_source) {
                                channel.output_scale = super::Override::NONE.output_scale;
                            }
                        }
                    }
                    fallback
                } else {
                    self.overrides_now(Some(status), &read)
                }
            };
            self.web.rewritten = Default::default();
            if self.overrides_unseen == Some(held) {
                self.overrides_unseen = None;
            }
            let firmware = self
                .device
                .as_ref()
                .map_or(0, |device| device.info.firmware);
            if wanted != held && firmware < OCTO_OVERRIDE_FROM {
                if !std::mem::replace(&mut self.overrides_held_noted, true) {
                    // i18n: a line of the event log; {0} is the firmware version the OCTO reports, {1} a version number such as 1017
                    self.events.note(&trf(
                        "The OCTO reports firmware {0}; Coldplate sends override packets only from firmware {1} on, so none is sent.",
                        &[&firmware, &OCTO_OVERRIDE_FROM],
                    ));
                }
            } else if wanted != held {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "overrides, sent when they differ from what the OCTO holds"
                )]
                port.send_overrides(&wanted)?;
                self.overrides_unseen = Some(wanted);
            }
        }
        Ok(())
    }

    fn load_start_profile(
        &mut self,
        running: Modules,
        port: &mut Option<&mut dyn Port>,
        now: Instant,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        if running.profiles
            && let Some(start) = self.start_profile.take()
            && !self.config.play.profiles.automatic
        {
            match self.switch_global(start, Chosen::Start, lend(port), now) {
                Ok(changed) => events.extend(changed),
                Err(message) => self
                    .events
                    // i18n: a line of the event log; the profile is a global profile, {0} says what went wrong
                    .note(&trf("Cannot switch profile: {0}", &[&message])),
            }
        }
        events
    }

    fn note_reads(&mut self, status: &Option<Status>, host: &[Option<i64>]) {
        let read = |id: &str| {
            let value = Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                .and_then(|source| source.read(status.as_ref(), host));
            exact(&self.fine_inputs, id, value)
        };
        self.runtime.note_reads(&self.config.play, &read);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "a step of a sample takes what the steps before it worked out"
    )]
    fn run_output_actions(
        &mut self,
        time: u64,
        status: &Option<Status>,
        host: &[Option<i64>],
        reached: &Reached,
        unsafe_link: bool,
        processes: &HashSet<String>,
        stored_changed: &mut bool,
        port: &mut Option<&mut dyn Port>,
        now: Instant,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        let held = self.hold_until.is_some_and(|until| time < until);
        let alerts_wait = self.asleep || self.alerts_from.is_some_and(|from| time < from);
        let due = {
            let read = |id: &str| {
                let value = Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                    .and_then(|source| source.read(status.as_ref(), host));
                exact(&self.fine_inputs, id, value)
            };
            let mut actions = std::borrow::Cow::Borrowed(self.config.play.actions.as_slice());
            if unsafe_link {
                for action in actions.to_mut() {
                    if reached.unsafe_action(action) {
                        action.active = false;
                    }
                }
            }
            self.runtime.actions(
                &actions,
                time,
                &read,
                processes,
                &mut self.state.stored.blocks,
                stored_changed,
                held,
                alerts_wait,
            )
        };
        self.keep_output_values(status, host, reached);
        for (index, id) in due.unread {
            self.note_unread(index, &id);
        }
        let any_ran = !due.run.is_empty();
        for (index, value) in due.run {
            let (ran, _) = self.run_action(index, value, time, lend(port), now);
            events.extend(ran);
        }
        if any_ran {
            events.push(self.actions_event());
        }
        events
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "a step of a sample takes what the steps before it worked out"
    )]
    fn follow_rules(
        &mut self,
        time: u64,
        status: &Option<Status>,
        host: &[Option<i64>],
        reached: &Reached,
        unsafe_link: bool,
        processes: &HashSet<String>,
        port: &mut Option<&mut dyn Port>,
        now: Instant,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        let (wanted, met) = {
            let read = |id: &str| {
                let value = Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                    .and_then(|source| source.read(status.as_ref(), host));
                exact(&self.fine_inputs, id, value)
            };
            let mut profiles = std::borrow::Cow::Borrowed(&self.config.play.profiles);
            if unsafe_link {
                for rule in &mut profiles.to_mut().rules {
                    if rule
                        .conditions
                        .iter()
                        .any(|condition| reached.unsafe_condition(condition))
                    {
                        rule.conditions.clear();
                    }
                }
            }
            self.runtime.profile(
                &profiles,
                time,
                self.doer.clock(),
                &read,
                processes,
                self.active_profile,
            )
        };
        if met != self.rules_met {
            self.rules_met.clone_from(&met);
            events.push(Event::Rules { met });
        }
        if let Some(profile) = wanted.filter(|profile| *profile != self.active_profile) {
            match self.switch_global(profile, Chosen::Rule, lend(port), now) {
                Ok(changed) => events.extend(changed),
                Err(message) => self
                    .events
                    // i18n: a line of the event log; the profile is a global profile, {0} says what went wrong
                    .note(&trf("Cannot switch profile: {0}", &[&message])),
            }
        }
        events
    }

    fn save_state_when_due(&mut self, time: u64, stored_changed: bool, now: Instant) {
        if stored_changed {
            self.state.touch(now);
        }
        if self.state.stored.shutdowns > 0
            && !self.config.service.maintenance
            && self
                .started
                .is_some_and(|started| time >= started + SHUTDOWN_GUARD)
        {
            self.state.stored.shutdowns = 0;
            self.state.touch(now);
        }
        if let Err(error) = self.state.save_if_due(now) {
            eprintln!("cannot keep the state: {error}");
        }
    }

    fn keep_in_history(
        &mut self,
        time: u64,
        report: Option<&[u8]>,
        units: Vec<(usize, Unit)>,
        host: Vec<Option<i64>>,
        running: Modules,
        events: &mut Vec<Event>,
    ) {
        let sample = Sample {
            octo_save_pending: self
                .device
                .as_ref()
                .is_some_and(|device| device.save_at.is_some()),
            time,
            report: report.map(hex::encode),
            units,
            host,
            fine: self.fine_inputs.clone(),
        };
        self.history.push_back(sample.clone());
        while self.history.len() > HISTORY_LEN {
            self.history.pop_front();
        }
        events.insert(0, Event::Sample(sample));
        if !self.config.play.sensors.is_empty() || !self.config.play.actions.is_empty() {
            let (sensors, actions) = self.runtime.block_values();
            events.insert(
                1,
                Event::Blocks {
                    sensors,
                    actions,
                    waiting: if running.outputs {
                        self.runtime.waiting()
                    } else {
                        Vec::new()
                    },
                },
            );
        }
    }

    fn record(&mut self, time: u64, status: Option<&Status>, host: &[Option<i64>]) -> bool {
        let read = |id: &String| {
            let value = Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                .and_then(|source| source.read(status, host));
            exact(&self.fine_inputs, id, value)
        };
        let prune = time >= self.prune_at || time + PRUNE_INTERVAL < self.prune_at;
        if prune {
            self.prune_at = time + PRUNE_INTERVAL;
        }
        for log in &self.config.logs {
            self.logs.record(time, log, read, prune, &self.events);
        }

        if self.standing_by {
            return false;
        }
        let mut changed = false;
        let mut labels = None;
        for (index, export) in self.config.exports.iter().enumerate() {
            if !export.active {
                continue;
            }
            let Some((target, waits)) = self.automatic.due(export, time) else {
                continue;
            };
            let labels = labels.get_or_insert_with(|| self.export_labels(status));
            let in_use = self
                .exporting
                .iter()
                .any(|export| export.path == target.path)
                || self.config.exports[index + 1..]
                    .iter()
                    .any(|later| later.shares_file(export));
            let snapshot = exports::Snapshot::capture(time, export, labels, waits, read);
            changed |= self.automatic.submit(
                target,
                snapshot,
                in_use,
                &self.folders.exports,
                &self.events,
            );
        }
        changed
    }

    /// The unit of every value of the computer and of every software sensor that is fed.
    pub(super) fn held_units(&self) -> HashMap<String, Unit> {
        let host = self.host_sensors.iter();
        let host = host.map(|sensor| (format!("host/{}", sensor.id), sensor.unit));
        let fed = SoftwareSensor::all()
            .zip(self.feeding_units())
            .filter_map(|(sensor, unit)| Some((format!("octo/soft{}", sensor.number()), unit?)));
        host.chain(fed).collect()
    }

    fn export_labels(&self, status: Option<&Status>) -> exports::Labels {
        let folder = self.device.as_ref().map(|device| {
            let serial = &device.info.serial;
            let description = self.config.descriptions.get(serial);
            values::device_folder(serial, description.map_or("", String::as_str))
        });
        let device = self
            .device
            .as_ref()
            .zip(folder.as_deref())
            .map(|(device, folder)| (folder, &device.names));
        let serial = self
            .device
            .as_ref()
            .map(|device| device.info.serial.clone());
        let held = self.held_units();
        let mut labels: exports::Labels =
            values::catalogue(&self.host_sensors, device, &self.config.software_sensors)
                .into_iter()
                .rev()
                .map(|info| {
                    // The Windows software calls every value of a fan by the name of the fan.
                    let title = if info.id.starts_with("octo/fan") {
                        info.path.last().unwrap_or(&info.title)
                    } else {
                        &info.title
                    };
                    let label = exports::Label {
                        title: title.clone(),
                        held: held.get(&info.id).copied(),
                        column: Column::Known {
                            name: info.title.clone(),
                            unit: info.unit,
                        },
                        serial: serial.clone().filter(|_| info.id.starts_with("octo/")),
                        name: info.title,
                        unit: info.unit,
                    };
                    (info.id, label)
                })
                .collect();
        let Some(device) = &self.device else {
            return labels;
        };
        for (sensor, unit) in SoftwareSensor::all().zip(self.feeding_units()) {
            if unit.is_some() {
                continue;
            }
            let name = device.names.get(NameSlot::SoftwareSensor(sensor));
            let held = status
                .filter(|status| status.software_sensors[sensor.index()].is_some())
                .and_then(|status| match status.software_units[sensor.index()] {
                    values::WHOLE_NUMBER => Some(Unit::Number),
                    code => values::unit_held(code),
                });
            let id = format!("octo/soft{}", sensor.number());
            let label = labels.entry(id.clone()).or_insert(exports::Label {
                title: id.clone(),
                held: None,
                name: id,
                unit: "",
                serial: serial.clone(),
                column: Column::Missing,
            });
            label.held = held;
            label.column = Column::Unfed {
                name,
                held: held.map(Unit::symbol),
            };
        }
        labels
    }

    fn software_sensor_values(
        &self,
        host: &[Option<i64>],
    ) -> [Option<SoftwareSensorValue>; SoftwareSensor::COUNT] {
        let followed = self
            .device
            .as_ref()
            .map(|device| followed_software_sensors(&device.settings))
            .unwrap_or_default();
        let mut values = [None; SoftwareSensor::COUNT];
        for (sensor, value) in values.iter_mut().enumerate() {
            let Some(id) = &self.config.software_sensors[sensor] else {
                continue;
            };
            if !values::can_feed_device(id) || self.looped.contains(&loops::octo_slot(sensor)) {
                continue;
            }
            let Some(index) = self.host_sensors.iter().position(|host| &host.id == id) else {
                continue;
            };
            let Some(hundredths) = host.get(index).copied().flatten() else {
                continue;
            };
            let unit = self.host_sensors[index].unit;
            if followed[sensor] && !values::fed_in_hundredths(unit) {
                continue;
            }
            *value = software_sensor_value(
                hundredths,
                self.host_sensors[index].unit,
                self.config.software_scaling[sensor],
            );
        }
        values
    }
}
