use std::collections::VecDeque;
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::{DeviceInfo, Event, ProblemKind, Request, hex};
use coldplate_proto::octo::{Names, Setting, Settings, SoftwareSensor, Status};
use coldplate_proto::versions::{self, Listening, Look, NotRunning};

use super::{
    Device, DeviceError, OctoBinding, Port, Session, WRITTEN_KEPT, problem_kind, screen, sound,
    upper_first,
};
use crate::effects::{Note, Shown};
use crate::guard;
use crate::profiles::ProfileStore;

const FOREIGN_NOTE_GAP: Duration = Duration::from_secs(60);
const REFRESH_TRIES: u8 = 3;
const NOT_TAKEN_AFTER: u8 = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Readback {
    Status,
    Refresh,
    Restart,
    Reopen,
    Save,
}

#[derive(Default)]
pub(super) struct OctoChecks {
    pub(super) firmware: Listening,
    pub(super) reports: Option<Readback>,
    pub(super) checked_at: Option<Instant>,
    pub(super) skipped_feed: bool,
    pub(super) status_pending: bool,
    pub(super) alarm_pair: Option<(Settings, Names)>,
}

impl OctoChecks {
    pub(super) fn pending(&self) -> bool {
        self.status_pending || self.firmware.pending() || self.reports.is_some()
    }

    pub(super) fn awaiting_status(&self) -> bool {
        matches!(
            self.reports,
            Some(Readback::Status | Readback::Refresh | Readback::Restart)
        )
    }

    pub(super) fn read_pair(
        &mut self,
        port: &mut dyn Port,
        reason: Readback,
    ) -> Result<(Settings, Names), DeviceError> {
        let pair = port
            .read_settings()
            .and_then(|settings| Ok((settings, port.read_names()?)));
        if pair.is_err() {
            self.reports.get_or_insert(reason);
        }
        pair
    }

    pub(super) fn reports_checked(&mut self) {
        if self.reports.take().is_some() {
            self.checked_at = Some(Instant::now());
        }
    }
}

impl Device {
    pub(super) fn observe_settings(&mut self, settings: Settings) {
        if self.settings != settings {
            self.written.clear();
            self.saved = None;
            self.told = None;
            self.settings = settings;
        }
    }
}

impl Session {
    pub(crate) fn handle_queued<P: Port>(
        &mut self,
        client: u64,
        request: Request,
        port: &mut Option<P>,
        queued: Instant,
        now: Instant,
    ) -> super::Outcome {
        if matches!(request, Request::RememberOcto { .. }) {
            if self.octo_changed_since(queued) {
                return super::Outcome::failed(super::octo_changed_message());
            }
            if self.has_device()
                && client != 0
                && self
                    .octo_clients
                    .get(&client)
                    .is_some_and(|binding| *binding != OctoBinding::Seen(self.octo_connection))
            {
                return super::Outcome::failed(Self::other_octo());
            }
        }
        let queued = self.request_time(&request, queued);
        self.handle_with_port(client, request, port, queued, now)
    }

    pub(crate) fn request_time(&self, request: &Request, queued: Instant) -> Option<Instant> {
        if matches!(request, Request::ShareScreen { on: false })
            && self.octo_changed.is_none_or(|changed| queued > changed)
        {
            return None;
        }
        Some(queued)
    }

    pub fn waiting(&mut self, reason: &str, kind: ProblemKind) -> Vec<Event> {
        let problem = (reason.to_string(), kind);
        if self.device_problem.as_ref() == Some(&problem) {
            return Vec::new();
        }
        self.device_problem = Some(problem);
        vec![Event::DeviceProblem {
            message: reason.to_string(),
            kind,
        }]
    }

    pub fn note_device_problem(&mut self, not: NotRunning, node: &std::path::Path) {
        let kind = problem_kind(not);
        let noted = (node.to_path_buf(), std::mem::discriminant(&kind));
        if !self.problems_noted.insert(noted) {
            return;
        }
        let reason = coldplate_device::octo::not_running(not);
        // i18n: a line of the event log; {0} is a device node such as /dev/hidraw3, {1} says why Coldplate sends the device nothing
        let line = trf(
            "Coldplate only listens to the OCTO at {0}: {1}.",
            &[&node.display(), &reason],
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
        let title = match not {
            // i18n: the title of a notification
            NotRunning::UpdateMode => tr("The OCTO reports firmware version 1"),
            NotRunning::NotAVersion(firmware) => {
                // i18n: the title of a notification; {0} is the number the device reports as its firmware version
                trf("The OCTO reports firmware version {0}", &[&firmware])
            }
            // i18n: the title of a notification
            NotRunning::Short { .. } => tr("The OCTO's status report cannot be read"),
            // i18n: the title of a notification
            NotRunning::Silent => tr("The OCTO sends no status reports"),
        };
        self.doer.notify(&Note {
            source: "device-state",
            title: &title,
            // i18n: a notification; {0} says why Coldplate sends the device nothing, as a sentence
            text: &trf(
                "{0}. Coldplate does not control the OCTO's fans or pump: check that they run.",
                &[&upper_first(&reason)],
            ),
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
    }

    pub fn take_reopen(&mut self) -> bool {
        std::mem::take(&mut self.reopen)
    }

    pub fn has_device(&self) -> bool {
        self.device.is_some()
    }

    pub fn connected(
        &mut self,
        port: &mut dyn Port,
        info: DeviceInfo,
    ) -> Result<Vec<Event>, DeviceError> {
        if let Look::Not(not) = versions::of_firmware(info.firmware) {
            return Err(DeviceError::NotRunning(not));
        }
        let mut settings = port.read_settings()?;
        let names = port.read_names()?;
        if self
            .state
            .stored
            .checked_alarms_for
            .as_ref()
            .is_some_and(|serial| *serial != info.serial)
        {
            self.state.stored.check_alarms = true;
        }
        let mut verification = None;
        let restored = match self.reconcile_alarm(
            &info.serial,
            &mut settings,
            &names,
            port,
            None,
            &mut verification,
        ) {
            Ok(written) => written.then(|| settings.checksum()),
            Err(error) => {
                if let Some(record) = self.state.stored.alarms_off.get(&info.serial) {
                    let name = Self::alarm_name(&names, record.alarms.trailing_zeros());
                    self.alarm_left_off(&name, &error);
                }
                None
            }
        };
        let profiles = ProfileStore::new(&self.folders.profiles, &info.serial);
        self.keep_profiles(&info, &settings, &names, &profiles)?;
        self.park_connection();
        let (mut written, saved) = match self.device.take() {
            Some(before) if before.info.serial == info.serial && before.settings == settings => {
                (before.written, before.saved)
            }
            _ => (VecDeque::new(), None),
        };
        if let Some(checksum) = restored {
            written.push_back(checksum);
            if written.len() > WRITTEN_KEPT {
                written.pop_front();
            }
        }
        self.device_problem = None;
        self.problems_noted.clear();
        self.reading.0 = None;
        self.reset_shown = None;
        self.overrides_unseen = None;
        self.listening = OctoChecks {
            reports: verification,
            ..OctoChecks::default()
        };
        self.overrides_held_noted = false;
        self.sent_software = [false; SoftwareSensor::COUNT];
        self.sent_units = Default::default();
        self.not_taken = [0; SoftwareSensor::COUNT];
        self.not_taken_noted = false;
        self.screen = screen::Screen::default();
        self.sound = sound::Sound::default();
        if let Some(prior) = self.unchecked_starts.get(&info.serial) {
            if self.state.stored.devices.get(&info.serial) == Some(prior) {
                self.listening.reports = Some(Readback::Restart);
            } else {
                self.unchecked_starts.remove(&info.serial);
            }
        }
        let mut held_by_change = self.returning_change(&info.serial, &settings, &names);
        let save_marker = super::saves::Marker::new(&self.folders, &info.serial);
        let interrupted = !self.parked_saves.contains_key(&info.serial)
            && save_marker.pending()
            && self.held_saves.insert(info.serial.clone());
        if interrupted {
            self.events.note_as(
                coldplate_ipc::Category::Warning.name(),
                &Self::save_held_message(),
            );
        }
        let observed_at = port.opened_at();
        let mut ours = false;
        if interrupted && let Some(record) = save_marker.for_device(&info) {
            ours = record.wrote(&settings);
            let history = &mut self.state.stored.devices;
            if let Some((starts, uptime)) = record.observed_at {
                let last = history.entry(info.serial.clone()).or_insert_with(|| {
                    crate::state::DeviceSeen {
                        checksum: settings.checksum(),
                        firmware: info.firmware,
                        ..Default::default()
                    }
                });
                last.starts = starts;
                last.uptime = uptime;
            }
            held_by_change = record.written_names(&settings);
            if held_by_change.is_some()
                && let Some(notice) = history
                    .get(&info.serial)
                    .and_then(|last| last.notice.as_ref())
                && (notice.last
                    || settings.get(Setting::ActiveProfile) == i32::from(notice.profile))
            {
                self.profile_answers.insert(
                    info.serial.clone(),
                    super::profiles::ProfileAnswer::Shown(settings.clone(), names.clone()),
                );
            }
        }
        let trusted = self
            .state
            .stored
            .devices
            .get(&info.serial)
            .is_some_and(|seen| seen.last_kept);
        self.device = Some(Device {
            last: super::last::Last::new(&self.folders, &info.serial, trusted, &settings),
            save_marker,
            observed_at,
            save_held: self.held_saves.contains(&info.serial),
            info,
            settings,
            names,
            profiles,
            written,
            told: None,
            save_at: None,
            saved,
            held_by_change,
            recovered_reports: false,
            kept: self.folders.before_write.clone(),
        });
        if ours {
            self.keep_last();
        }
        self.observe_alarm(&mut Vec::new());
        self.resume_save(&mut Vec::new());
        self.resume_question();
        self.retire_question();
        self.fresh = true;
        self.reopen = false;
        self.restart_pending = None;
        self.refresh_failures = 0;
        self.mark_named_pumps();
        self.home_assistant_connected();
        self.break_speed_runs();
        self.refresh_scales();
        self.octo_connection += 1;
        for binding in self.octo_clients.values_mut() {
            if *binding == OctoBinding::Waiting {
                *binding = OctoBinding::Seen(self.octo_connection);
            }
        }
        self.octo_changed = Some(Instant::now());
        let mut events = self.device_events();
        events.push(self.overrides_event());
        self.tell_holds(&mut events);
        Ok(events)
    }

    pub fn disconnected(&mut self) -> Vec<Event> {
        self.park_connection();
        self.listening = OctoChecks::default();
        self.device = None;
        self.reading.0 = None;
        self.reset_shown = None;
        self.overrides_unseen = None;
        self.octo_connection += 1;
        self.octo_changed = Some(Instant::now());
        self.screen = screen::Screen::default();
        self.sound = sound::Sound::default();
        self.forget_until = None;
        self.reopen = false;
        self.sent_software = [false; SoftwareSensor::COUNT];
        self.sent_units = Default::default();
        self.not_taken = [0; SoftwareSensor::COUNT];
        self.break_speed_runs();
        self.refresh_scales();
        vec![
            Event::Device {
                device: None,
                connection: self.octo_connection,
            },
            self.state_event(),
            self.scales_event(),
        ]
    }

    pub(crate) fn begin_pass(&mut self) {
        if let Some(device) = &mut self.device {
            device.recovered_reports = false;
        }
    }

    pub fn refresh(&mut self, port: &mut dyn Port) -> Result<Vec<Event>, DeviceError> {
        self.begin_pass();
        self.refresh_in_pass(port)
    }

    fn failed_refresh(&mut self, error: DeviceError) -> Result<(), DeviceError> {
        self.refresh_failures = self.refresh_failures.saturating_add(1);
        if self.refresh_failures >= REFRESH_TRIES {
            return Err(error);
        }
        if self.refresh_failures == 1 {
            // i18n: a line of the event log; {0} says what went wrong
            self.events.note(&trf(
                        "Reading the OCTO's settings and names failed: {0}. Coldplate tries again; the third failure in a row loses the device.",
                        &[&error],
                    ));
        }
        Ok(())
    }

    pub(crate) fn refresh_in_pass(
        &mut self,
        port: &mut dyn Port,
    ) -> Result<Vec<Event>, DeviceError> {
        let Some(device) = &self.device else {
            return Ok(Vec::new());
        };
        if self.listening.reports == Some(Readback::Reopen) && !self.reopen {
            let mut events = self.read_again(port)?;
            self.listening.reports_checked();
            self.observe_alarm(&mut events);
            return Ok(events);
        }
        if device.save_at.is_some()
            || self.listening.firmware.pending()
            || self.listening.status_pending
            || self
                .listening
                .reports
                .is_some_and(|reason| reason != Readback::Refresh)
        {
            return Ok(Vec::new());
        }
        if device.recovered_reports {
            self.refresh_failures = 0;
            let mut events = Vec::new();
            self.observe_alarm(&mut events);
            return Ok(events);
        }
        let (settings, names) = match self.listening.read_pair(port, Readback::Refresh) {
            Ok(both) => both,
            Err(error) if error.sent_nothing() => return Ok(Vec::new()),
            Err(error) => {
                self.failed_refresh(error)?;
                return Ok(Vec::new());
            }
        };
        self.refresh_failures = 0;
        if settings != device.settings {
            self.listening.reports = Some(Readback::Refresh);
        }
        if self.listening.awaiting_status() {
            if self
                .alarm_recovery()
                .is_some_and(|alarm| super::alarms::switched_alarms(&settings) & alarm.alarms != 0)
            {
                self.listening.alarm_pair = Some((settings, names));
            }
            return Ok(Vec::new());
        }
        let mut events = self.accept_reports(settings, names);
        self.observe_alarm(&mut events);
        Ok(events)
    }

    fn note_foreign_settings(&mut self, differences: usize, port: &mut dyn Port) {
        let quiet = self
            .foreign_noted
            .is_some_and(|noted| noted.elapsed() < FOREIGN_NOTE_GAP);
        if differences > 0 && !quiet {
            self.foreign_noted = Some(Instant::now());
            // i18n: a line of the event log; {n} is a number of settings
            let mut said = trn(
                "The OCTO holds {n} setting Coldplate did not write; the window shows it now.",
                "The OCTO holds {n} settings Coldplate did not write; the window shows them now.",
                differences,
                &[],
            );
            if let Some(programs) = self.other_writers(port) {
                said = format!("{said} {programs}");
            }
            self.events
                .note_as(coldplate_ipc::Category::Warning.name(), &said);
        }
    }

    pub(super) fn watch_device(
        &mut self,
        status: &Status,
        port: &mut dyn Port,
        now: Instant,
    ) -> Result<Vec<Event>, DeviceError> {
        let Some(device) = &self.device else {
            return Ok(Vec::new());
        };
        if self.listening.reports == Some(Readback::Reopen) {
            return Ok(Vec::new());
        }
        let serial = device.info.serial.clone();
        let mut last = self.state.stored.devices.get(&serial).cloned();
        let kept_firmware = last.as_ref().map(|last| last.firmware);
        let before = last.as_ref().map(|last| last.checksum);
        let pending = self.restart_pending;
        let Some((seen, keep)) =
            guard::look(&mut last, &mut self.restart_pending, status, &|checksum| {
                device.written.contains(&checksum)
            })
        else {
            self.listening.status_pending |= last.as_ref().is_some_and(|before| {
                before.starts != status.starts || before.checksum != status.settings_checksum
            });
            return Ok(Vec::new());
        };
        self.note_flow_scale(&serial, status.firmware, kept_firmware, now);
        let mut events = Vec::new();
        let mut seen = seen;
        seen.restarted |= self.listening.reports == Some(Readback::Restart);
        if seen.restarted
            && let Some(device) = self.device.as_mut()
        {
            if let Some(prior) = self.state.stored.devices.get(&serial) {
                self.unchecked_starts.insert(serial.clone(), prior.clone());
            }
            if !device.wrote_since_start(status) {
                let parked = self.parked_saves.remove(&serial);
                if device.save_held || device.save_at.is_some() || parked.is_some() {
                    device.save_marker.clear(&self.events);
                }
                if device.save_at.take().is_some() || parked.is_some() {
                    // i18n: a line of the event log
                    let line = tr(
                        "The OCTO started again before Coldplate saved its last change, so that change is gone. The OCTO runs the settings it had saved.",
                    );
                    self.events
                        .note_as(coldplate_ipc::Category::Warning.name(), &line);
                }
                if device.save_held {
                    device.save_held = false;
                    device.held_by_change = None;
                    self.held_saves.remove(&device.info.serial);
                    events.push(Event::OctoSaveHeld { held: false });
                    // i18n: a line of the event log
                    let line = tr(
                        "The OCTO started again and runs the settings and names it had saved, so no unsaved change is held any more. Check its settings and names.",
                    );
                    self.events
                        .note_as(coldplate_ipc::Category::Warning.name(), &line);
                }
            }
        }
        if seen.restarted
            || seen.other_settings
            || self.listening.status_pending
            || self.listening.awaiting_status()
        {
            let refreshing = self.listening.reports == Some(Readback::Refresh);
            match self.read_again(port) {
                Ok(read) => {
                    self.refresh_failures = 0;
                    if read
                        .iter()
                        .any(|event| matches!(event, Event::Settings { .. }))
                    {
                        seen.other_settings = true;
                    }
                    self.listening.reports_checked();
                    events.extend(read);
                }
                Err(error) if error.sent_nothing() || refreshing => {
                    if !error.sent_nothing() {
                        self.failed_refresh(error)?;
                    }
                    self.restart_pending = pending;
                    if seen.restarted {
                        self.listening.reports = Some(Readback::Restart);
                    }
                    return Ok(events);
                }
                Err(error) => return Err(error),
            }
            self.observe_alarm(&mut events);
        }
        if std::mem::take(&mut self.listening.status_pending) {
            self.listening.checked_at = Some(Instant::now());
        }
        if let Some(device) = self.device.as_mut() {
            device.observed_at = Some((status.starts, status.uptime_deciseconds));
        }
        if let Some(device) = self.device.as_mut()
            && let Some(shown) = device
                .written
                .iter()
                .rposition(|checksum| *checksum == status.settings_checksum)
        {
            device.written.drain(..shown);
        }
        if let Some(device) = self.device.as_mut()
            && !seen.restarted
            && seen.other_settings
            && device.written.contains(&device.settings.checksum())
        {
            seen.other_settings = false;
            device.told = None;
        }
        self.watch_save(status.settings_checksum, now);
        if let Some(mut last) = last {
            last.notice = self.unresolved_profile().cloned();
            self.state.stored.devices.insert(serial.clone(), last);
        }
        if keep {
            self.state.touch(now);
        }
        if seen.restarted && !self.fresh {
            self.reopen = true;
        }
        self.fresh = false;
        if seen.restarted {
            // i18n: a line of the event log; {0} is how many times the device has started in its life
            self.events.note(&trf(
                "The OCTO started again (start {0})",
                &[&status.starts],
            ));
        }
        if let Some((from, to)) = seen.firmware_changed {
            // i18n: a line of the event log; {0} and {1} are firmware version numbers
            self.events.note(&trf(
                "The OCTO's firmware changed from {0} to {1}.",
                &[&from, &to],
            ));
        }
        if kept_firmware != Some(status.firmware) && !versions::OCTO.knows(status.firmware) {
            // i18n: a line of the event log; {0} lists firmware version numbers such as "1021", {1} is a firmware version number
            self.events.note(&trf(
                "Coldplate was tested on firmware {0}; this OCTO runs {1}. Its settings layout was checked and fits.",
                &[&versions::OCTO.tested_text(), &status.firmware],
            ));
        }
        if (seen.restarted || seen.other_settings) && !self.state.holds_settings() {
            events.extend(self.compare_with_last(seen, before, status, port, now));
            self.unchecked_starts.remove(&serial);
        } else {
            self.seed_last();
        }
        Ok(events)
    }

    pub(super) fn watch_taken(&mut self, status: &Status) {
        if self.listening.skipped_feed {
            self.not_taken.fill(0);
            return;
        }
        for ((count, sent), shown) in self
            .not_taken
            .iter_mut()
            .zip(self.sent_software)
            .zip(&status.software_sensors)
        {
            *count = if sent && shown.is_none() {
                count.saturating_add(1)
            } else {
                0
            };
        }
        if self.not_taken_noted || self.not_taken.iter().all(|count| *count < NOT_TAKEN_AFTER) {
            return;
        }
        self.not_taken_noted = true;
        let sensors: Vec<String> = (1..=SoftwareSensor::COUNT)
            .zip(self.not_taken)
            .filter(|(_, count)| *count >= NOT_TAKEN_AFTER)
            .map(|(number, _)| number.to_string())
            .collect();
        // i18n: a line of the event log; {0} is a number of status reports, about one a second; {1} lists software sensor numbers such as "1, 4"
        let line = trf(
            "The last {0} status reports of the OCTO show no value for software sensors Coldplate sends values to ({1}). Fans that follow them run at fallback power.",
            &[&NOT_TAKEN_AFTER, &sensors.join(", ")],
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
        self.doer.notify(&Note {
            source: "device-state",
            // i18n: the title of a notification
            title: &tr("The OCTO does not take software sensor values"),
            text: &line,
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
    }

    pub(super) fn read_again(&mut self, port: &mut dyn Port) -> Result<Vec<Event>, DeviceError> {
        let Some(device) = &self.device else {
            return Ok(Vec::new());
        };
        let (settings, names) = self.listening.read_pair(port, Readback::Status)?;
        let differences = if self.listening.awaiting_status() && settings != device.settings {
            settings.differences(&device.settings).len().max(1)
        } else {
            0
        };
        if let Some(wrote) = device
            .owed_names()
            .filter(|wrote| {
                **wrote != names
                    || (self.listening.reports == Some(Readback::Save)
                        && device.owed_settings() != Some(&settings))
            })
            .cloned()
        {
            let mut events = self.hold_changed_save((settings, names), wrote);
            events.extend(self.mark_named_pumps());
            return Ok(events);
        }
        let events = self.accept_reports(settings, names);
        self.note_foreign_settings(differences, port);
        Ok(events)
    }

    pub(super) fn accept_reports(&mut self, settings: Settings, names: Names) -> Vec<Event> {
        let answering = self.changed_notice().is_some();
        let Some(device) = self.device.as_mut() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        let changed = settings != device.settings || names != device.names;
        if changed {
            if answering {
                if device.pending_mismatch()
                    && (device.owed_settings() != Some(&settings)
                        || device.owed_names() != Some(&names))
                    && let Some(wrote) = device.owed_names().cloned()
                {
                    let mut held = self.hold_changed_save((settings, names), wrote);
                    held.extend(self.mark_named_pumps());
                    return held;
                }
                device.held_by_change = None;
            }
            self.listening.checked_at = Some(Instant::now());
        }
        if settings != device.settings {
            device.observe_settings(settings);
            events.push(Event::Settings {
                report: hex::encode(device.settings.as_report()),
            });
            events.push(Self::profiles_event(device));
        }
        if names != device.names {
            device.names = names;
            events.push(Event::Names {
                report: hex::encode(device.names.as_report()),
            });
            events.extend(self.mark_named_pumps());
        }
        if answering && changed {
            events.extend(self.retire_question());
        }
        events
    }
}
