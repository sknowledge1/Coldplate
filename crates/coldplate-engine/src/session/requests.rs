use std::collections::HashSet;
use std::fs;
use std::io;
use std::ops::ControlFlow::{self, Break, Continue};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::logfile::{self, LogFile};
use coldplate_ipc::play::{MQTT_TEST_TOPIC, is_id};
use coldplate_ipc::values;
use coldplate_ipc::{
    AccountKind, Accounts, Action, AudioFilter, Deed, Event, Hotkey, OutputAction, Request,
    SensorScaling, ServiceSettings, i18n,
};
use coldplate_proto::octo::{Fan, MAX_NAME_LEN, NameSlot, SoftwareSensor, alarms_raised_at_once};

use super::older_window;
use super::scheduling::Chosen;
use super::selection;
use super::writes::{Keeping, NOT_FOR_A_DEVICE};
use super::{
    EXPORT_THREAD, MOST_DEEDS, MOST_NAME_LEN, MOST_OF_A_KIND, MOST_VALUES, OctoBinding, Outcome,
    Port, Session, in_quotes, lend, name_ok, octo_changed_message,
};
use crate::datalog::{ChartFile, LogFiles};
use crate::effects::{Errand, Mail, Message};
use crate::guard;
use crate::logread::Read;

impl Session {
    fn test_account(&mut self, kind: AccountKind, name: &str) -> Outcome {
        let errand = Errand::Test(kind, name.to_string());
        match kind {
            AccountKind::Mail => {
                let Some(account) = self.config.accounts.mail.iter().find(|a| a.name == name)
                else {
                    // i18n: {0} is the name of an account
                    return Outcome::failed(trf(
                        "There is no e-mail account {0}.",
                        &[&in_quotes(name)],
                    ));
                };
                let mail = Mail {
                    to: account.address().to_string(),
                    to_name: account.name_shown().to_string(),
                    // i18n: the subject of the test e-mail of an account; {0} is the name of the account
                    subject: trf("Coldplate e-mail test, {0}", &[&account.name]),
                    // i18n: all the test e-mail of an account says
                    text: tr("E-mail test."),
                };
                self.doer.mail(account, &mail, errand);
            }
            AccountKind::Mqtt => {
                let Some(account) = self.config.accounts.mqtt.iter().find(|a| a.name == name)
                else {
                    // i18n: {0} is the name of an account
                    return Outcome::failed(trf(
                        "There is no MQTT account {0}.",
                        &[&in_quotes(name)],
                    ));
                };
                let message = Message {
                    topic: MQTT_TEST_TOPIC.to_string(),
                    payload: format!("Account Test, {}", account.name),
                    retain: false,
                };
                self.doer.mqtt(account, &message, errand);
            }
        }
        Outcome::done(Vec::new())
    }

    fn set_actions(&mut self, mut actions: Vec<OutputAction>, too_old: bool) -> Outcome {
        if actions.len() > MOST_OF_A_KIND {
            return Outcome::failed(trn(
                "There can be at most {n} output action.",
                "There can be at most {n} output actions.",
                MOST_OF_A_KIND,
                &[],
            ));
        }
        for action in &actions {
            if !name_ok(&action.name) {
                return Outcome::failed(trn(
                    "An output action needs a name of at most {n} character.",
                    "An output action needs a name of at most {n} characters.",
                    MOST_NAME_LEN,
                    &[],
                ));
            }
            if let Some(problem) = action.graph.problem() {
                // i18n: {0} is the name of a thing, {1} what is wrong with it
                return Outcome::failed(trf("{0}: {1}", &[&in_quotes(&action.name), &problem]));
            }
            let short = |texts: &[&String]| texts.iter().all(|text| text.len() <= 2000);
            let data_ok = |data: &Vec<String>| {
                data.len() <= coldplate_ipc::play::MOST_DATA
                    && data.iter().all(|id| id.len() <= 300)
            };
            let unit_ok = |unit: &str| {
                unit.len() <= 256
                    && !unit.starts_with('-')
                    && unit
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || ":-_.@\\".contains(c))
            };
            let action_ok = match &action.action {
                Action::None => true,
                Action::SwitchProfile { profile } => self.config.play.profiles.has(*profile),
                Action::RunCommand { command } => short(&[command]),
                Action::StartUnit { unit } => unit_ok(unit),
                Action::Sound { sound } => short(&[sound]),
                Action::Popup {
                    title,
                    text,
                    seconds,
                    sound,
                    data,
                } => short(&[title, text, sound]) && *seconds <= 86_400 && data_ok(data),
                Action::Notification {
                    title,
                    text,
                    seconds,
                    sound,
                    data,
                } => short(&[title, text, sound]) && *seconds <= 86_400 && data_ok(data),
                Action::Log { text, data } | Action::Journal { text, data } => {
                    short(&[text]) && data_ok(data)
                }
                Action::SetInput {
                    input,
                    value,
                    control,
                } => short(&[input, control]) && value.is_finite(),
                Action::Computer { .. } => true,
                Action::Email {
                    account,
                    to,
                    to_name,
                    subject,
                    text,
                    data,
                } => short(&[account, to, to_name, subject, text]) && data_ok(data),
                Action::Mqtt {
                    account,
                    topic,
                    payload,
                    data,
                    ..
                } => short(&[account, topic, payload]) && data_ok(data),
            };
            let times_ok =
                action.delay <= 86_400 && action.limit <= 86_400 && action.repeat <= 86_400;
            if !action_ok || !times_ok || !short(&[&action.message]) {
                // i18n: {0} is the name of what is not set up sensibly
                return Outcome::failed(trf(
                    "{0} is not set up sensibly.",
                    &[&in_quotes(&action.name)],
                ));
            }
        }
        let stored = &self.config.play.actions;
        crate::reading_ids::settle_actions(&mut actions, stored, too_old);
        let listed_before = self.automation_readings();
        let before = &self.config.play.actions;
        let last = actions.iter().map(|action| {
            let same = |old: &OutputAction| old.id == action.id && old.graph == action.graph;
            let at = before.iter().position(same)?;
            self.output_last.get(at).copied().flatten()
        });
        let last = last.collect();
        let mut changed = self.config.clone();
        changed.play.actions = actions;
        if let Err(message) = self.commit_play(changed) {
            return Outcome::failed(message);
        }
        self.output_last = last;
        let mut events = self.readings_listed(&listed_before);
        events.push(self.actions_event());
        Outcome::done(events)
    }

    fn set_hotkeys(&mut self, mut hotkeys: Vec<Hotkey>) -> Outcome {
        let hotkeys_ok = hotkeys.len() <= MOST_OF_A_KIND
            && hotkeys.iter().all(|hotkey| {
                name_ok(&hotkey.name)
                    && hotkey.keys.len() <= 60
                    && (hotkey.id.is_empty() || is_id(&hotkey.id))
                    && hotkey.actions.len() <= MOST_DEEDS
                    && hotkey.actions.iter().all(|deed| {
                        matches!(deed, Deed::DeviceProfile { .. })
                            || Self::deed_ok(deed, &self.config.play.profiles, true)
                    })
            });
        if !hotkeys_ok {
            return Outcome::failed(tr("The hotkeys are not set up sensibly."));
        }
        let stored = &self.config.play.hotkeys;
        crate::reading_ids::settle_hotkeys(&mut hotkeys, stored);
        crate::hotkeys::renew_ids(&mut hotkeys, stored);
        if hotkeys.iter().any(|hotkey| {
            hotkey.loads_device_profile() && !stored.iter().any(|old| old.does_as(hotkey))
        }) {
            // i18n: refused when a hotkey from an old settings file that loads a device profile itself is changed or copied, or such an action is added
            return Outcome::failed(tr(
                "A hotkey cannot be given a device profile action. To change a hotkey that has one, \
                 remove that action first.",
            ));
        }
        for key in &hotkeys {
            if stored
                .iter()
                .any(|old| old.id == key.id && old.name == key.name)
            {
                continue;
            }
            if hotkeys.iter().any(|direct| {
                direct.loads_device_profile() && (key.name == direct.name || key.name == direct.id)
            }) {
                // i18n: {0} is a name that would call an old hotkey by name or by id
                return Outcome::failed(trf(
                    "The name {0} would run a hotkey that loads a device profile. Choose another name.",
                    &[&in_quotes(&key.name)],
                ));
            }
        }
        let reaches = |list: &[Hotkey], direct: &Hotkey| {
            crate::hotkeys::answering(list, &direct.name).is_some_and(|at| list[at].id == direct.id)
        };
        if let Some(direct) = hotkeys.iter().find(|direct| {
            direct.loads_device_profile() && reaches(&hotkeys, direct) && !reaches(stored, direct)
        }) {
            // i18n: {0} is the name of a hotkey from an old settings file that loads a device profile itself; refused when removing, renaming or moving another hotkey would make that name run it
            return Outcome::failed(trf(
                "After this change, the name {0} would run a hotkey that loads a device profile. \
                 Remove that hotkey or its device profile action first.",
                &[&in_quotes(&direct.name)],
            ));
        }
        let listed_before = self.automation_readings();
        let mut changed = self.config.clone();
        changed.play.hotkeys = hotkeys;
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        self.hotkeys_bound = false;
        let mut events = self.readings_listed(&listed_before);
        events.push(self.hotkeys_event());
        Outcome::done(events)
    }

    fn set_service(&mut self, mut settings: ServiceSettings) -> Outcome {
        settings.octo.clone_from(&self.config.service.octo);
        settings.aquaero.clone_from(&self.config.service.aquaero);
        if !i18n::languages()
            .iter()
            .any(|language| language.code == settings.language)
        {
            settings.language.clear();
        }
        settings.start_delay = settings.start_delay.min(coldplate_ipc::MOST_START_DELAY);
        settings.wake_hold = settings.wake_hold.min(coldplate_ipc::MOST_WAKE_HOLD);
        if settings.web.port < coldplate_ipc::LOWEST_WEB_PORT {
            // i18n: {0} and {1} are the lowest and the highest port number
            return Outcome::failed(trf(
                "The port has to be between {0} and {1}.",
                &[&coldplate_ipc::LOWEST_WEB_PORT, &u16::MAX],
            ));
        }
        let web_changed = settings.web != self.config.service.web;
        let filters = &mut settings.audio.filters;
        let ids: HashSet<u32> = filters.iter().map(|filter| filter.id).collect();
        if filters.len() > MOST_OF_A_KIND
            || ids.len() != filters.len()
            || filters.iter().any(|filter| !name_ok(&filter.name))
        {
            return Outcome::failed(tr("The audio filters are not set up sensibly."));
        }
        filters.iter_mut().for_each(AudioFilter::tidy);
        let monitor_changed = settings.monitor != self.config.service.monitor
            || settings.audio != self.config.service.audio;
        let maintenance_changed = settings.maintenance != self.config.service.maintenance;
        let (before, after) = (self.config.service.running(), settings.running());
        let language_changed = settings.language != self.config.service.language;
        let mut changed = self.config.clone();
        changed.service = settings;
        if changed.service.safe_mode
            && let Some(entry) = self
                .mark
                .as_ref()
                .and_then(|mark| changed.accounts.home_assistant.get_mut(mark))
        {
            entry.access.control = false;
            entry.access.values = false;
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        self.events.set_on(self.config.service.log_service);
        self.outputs.set_on(self.config.service.log_outputs);
        if language_changed {
            i18n::set_language(i18n::language_for(&self.config.service.language));
        }
        self.rediscover |= monitor_changed || language_changed;
        if maintenance_changed {
            self.events.note(&if self.config.service.maintenance {
                tr("Maintenance mode switched on: the automation is left alone.")
            } else {
                tr("Maintenance mode switched off. Output actions do nothing for another minute.")
            });
            self.hold_from_next = !self.config.service.maintenance;
            if self.config.service.maintenance {
                self.hold_until = None;
            }
        }
        if after.inputs && !before.inputs {
            self.input_values = Self::starting_inputs(&self.config.play.inputs, &self.state);
        }
        if after.virtual_sensors && !before.virtual_sensors {
            self.runtime.restart_sensors(&self.config.play);
        }
        if after.outputs && !before.outputs {
            self.runtime.restart_actions(&self.config.play);
            self.output_last.clear();
        }
        let mut events = vec![self.service_event()];
        if web_changed {
            if !self.config.service.web.on {
                self.web.shown = (Vec::new(), None);
                self.end_trim();
                events.push(self.overrides_event());
            }
            events.push(self.web_event());
        }
        Outcome::done(events)
    }

    fn set_accounts(&mut self, accounts: Accounts) -> Outcome {
        let text_ok = |text: &String| text.len() <= 300;
        let accounts_ok = accounts.mail.len() <= 16
            && accounts.mqtt.len() <= 16
            && accounts.mail.iter().all(|account| {
                name_ok(&account.name)
                    && [
                        &account.server,
                        &account.user,
                        &account.password,
                        &account.from,
                        &account.sender_name,
                    ]
                    .into_iter()
                    .all(text_ok)
            })
            && accounts.mqtt.iter().all(|account| {
                name_ok(&account.name)
                    && [&account.server, &account.user, &account.password]
                        .into_iter()
                        .all(text_ok)
            });
        if !accounts_ok {
            return Outcome::failed(tr("The accounts are not set up sensibly."));
        }
        let mut changed = self.config.clone();
        let renamed = accounts.renamed_since(&self.config.accounts);
        changed.accounts = accounts.keeping_passwords_of(&self.config.accounts);
        for action in &mut changed.play.actions {
            let (kind, used) = match &mut action.action {
                Action::Email { account, .. } => (AccountKind::Mail, account),
                Action::Mqtt { account, .. } => (AccountKind::Mqtt, account),
                _ => continue,
            };
            if let Some((_, _, after)) = renamed
                .iter()
                .find(|(of, before, _)| *of == kind && before == used)
            {
                used.clone_from(after);
            }
        }
        let followed = changed.play.actions != self.config.play.actions;
        match self.commit_play(changed) {
            Ok(()) => {
                let mut events = vec![self.accounts_event()];
                if followed {
                    events.push(self.actions_event());
                }
                Outcome::done(events)
            }
            Err(message) => Outcome::failed(message),
        }
    }

    fn set_description(&mut self, description: String) -> Outcome {
        let Some(device) = &self.device else {
            return Outcome::failed(tr("No OCTO is connected."));
        };
        let serial = device.info.serial.clone();
        let mut changed = self.config.clone();
        if description.is_empty() {
            changed.descriptions.remove(&serial);
        } else {
            changed.descriptions.insert(serial, description);
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        Outcome::done(self.description_event().into_iter().collect())
    }

    fn set_aquaero_name(&mut self, serial: String, key: &str, name: &str) -> Outcome {
        let here = self.seen.iter().any(|seen| {
            seen.product == coldplate_proto::aquaero::USB_PRODUCT_ID && seen.serial == serial
        });
        if serial.is_empty() || !here {
            return Outcome::failed(tr("This aquaero is no longer connected."));
        }
        let mut changed = self.config.clone();
        let names = changed.aquaero_names.entry(serial.clone()).or_default();
        if let Err(message) = names.set(key, name) {
            return Outcome::failed(message);
        }
        if names.is_empty() {
            changed.aquaero_names.remove(&serial);
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        let mut events = vec![self.aquaero_names_event()];
        events.extend(self.sensors_changed());
        Outcome::done(events)
    }

    fn set_software_scaling(&mut self, sensor: u8, scaling: SensorScaling) -> Outcome {
        let Some(sensor) = SoftwareSensor::from_number(usize::from(sensor)) else {
            return Outcome::failed(trf("There is no software sensor {0}.", &[&sensor]));
        };
        if !scaling.scale.is_finite() || !scaling.offset.is_finite() {
            return Outcome::failed(tr("The scale and the offset have to be numbers."));
        }
        if self.config.software_sensors[sensor.index()].is_none() {
            return Outcome::failed(tr(
                "Choose what feeds the software sensor before its multiplier and offset.",
            ));
        }
        let mut changed = self.config.clone();
        changed.software_scaling[sensor.index()] = scaling;
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        Outcome::done(vec![self.software_sensors_event()])
    }

    pub fn handle(
        &mut self,
        request: Request,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Outcome {
        self.handle_from(0, request, port, None, now)
    }

    fn targets_octo(&self, request: &Request) -> bool {
        match request {
            Request::SetSpeedScale { key, .. } => key.starts_with("octo/"),
            Request::RunAction { index } => self
                .config
                .play
                .actions
                .get(*index as usize)
                .is_some_and(|action| matches!(action.action, Action::SwitchProfile { .. })),
            Request::SetSettings { .. }
            | Request::EditOcto { .. }
            | Request::ApplyOcto { .. }
            | Request::WriteSettings { .. }
            | Request::SetName { .. }
            | Request::SetSoftwareSensor { .. }
            | Request::SetSoftwareSensorScale { .. }
            | Request::SetDeviceDescription { .. }
            | Request::SaveProfile { .. }
            | Request::SwitchProfile { .. }
            | Request::RenameProfile { .. }
            | Request::CopyFanToProfiles { .. }
            | Request::SetGlobalProfiles { .. }
            | Request::RemoveGlobalProfile { .. }
            | Request::SwitchGlobalProfile { .. }
            | Request::PressHotkey { .. }
            | Request::MarkPump { .. }
            | Request::KeepDeviceSettings { .. }
            | Request::ReadState
            | Request::ConfirmState { .. }
            | Request::ResolveAlarm { .. }
            | Request::ForgetAlarms { .. }
            | Request::SetOverride { .. }
            | Request::SetStripOverride { .. }
            | Request::LinkStripOverride { .. }
            | Request::LinkOverride { .. }
            | Request::SetScreenArea { .. }
            | Request::ShareScreen { .. }
            | Request::SetSoundSource { .. }
            | Request::SetSoundInput { .. } => true,
            _ => false,
        }
    }

    fn first_octo(&mut self, client: u64) -> &OctoBinding {
        self.octo_clients
            .entry(client)
            .or_insert(if self.device.is_some() {
                OctoBinding::Seen(self.octo_connection)
            } else {
                OctoBinding::Waiting
            })
    }

    fn use_octo(&mut self, client: u64, connection: u64, serial: Option<&str>) -> Outcome {
        let current = self
            .device
            .as_ref()
            .map(|device| device.info.serial.as_str());
        if connection != self.octo_connection || serial != current {
            if client != 0 {
                self.octo_clients.insert(client, OctoBinding::Refused);
            }
            return Outcome::failed(Self::other_octo());
        }
        if client != 0 {
            self.octo_clients
                .insert(client, OctoBinding::Seen(connection));
        }
        Outcome::done(Vec::new())
    }

    pub fn handle_with_port<P: Port>(
        &mut self,
        client: u64,
        request: Request,
        port: &mut Option<P>,
        queued: Option<Instant>,
        now: Instant,
    ) -> Outcome {
        let choosing = matches!(request, Request::RememberOcto { .. });
        let lent = port.as_mut().map(|port| port as &mut dyn Port);
        let outcome = self.handle_from(client, request, lent, queued, now);
        if choosing && outcome.reply.contains(&Event::Done) && !self.has_device() {
            *port = None;
        }
        outcome
    }

    pub fn handle_from(
        &mut self,
        client: u64,
        request: Request,
        port: Option<&mut dyn Port>,
        queued: Option<Instant>,
        now: Instant,
    ) -> Outcome {
        if self.targets_octo(&request) {
            if queued.is_some_and(|at| self.octo_changed_since(at))
                || (self.listening.status_pending
                    && !matches!(request, Request::ShareScreen { on: false }))
            {
                let message = octo_changed_message();
                if client == 0 {
                    self.note(&message);
                }
                return Outcome::failed(message);
            }
            if client != 0 {
                let current = self.octo_connection;
                match self.first_octo(client) {
                    OctoBinding::Waiting => {}
                    OctoBinding::Seen(connection) if *connection == current => {}
                    _ => return Outcome::failed(Self::other_octo()),
                }
            }
        }
        let before = self.profile_status();
        let mut outcome = self.answer_request(client, request, port, now);
        if let Some(event) = self.stop_unused_screen() {
            outcome.broadcast.push(event);
        }
        self.tell_profile_status(before, &mut outcome.broadcast);
        if !self.has_device()
            && outcome.broadcast.iter().any(|e| {
                matches!(
                    e,
                    Event::Overrides { .. }
                        | Event::SoftwareSensors { .. }
                        | Event::GlobalProfiles { .. }
                        | Event::Hotkeys { .. }
                )
            })
            && !outcome
                .broadcast
                .iter()
                .any(|e| matches!(e, Event::Service { .. }))
        {
            outcome.broadcast.push(self.service_event());
        }
        self.tell_holds(&mut outcome.broadcast);
        outcome
    }

    fn answer_request(
        &mut self,
        client: u64,
        request: Request,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Outcome {
        let held = port.is_some() && self.listening.pending();
        let mut port = port.filter(|_| !held);
        match self.answer_families(client, request, &mut port, held, now) {
            Break(outcome) => outcome,
            Continue(request) => self.answer_device_writes(request, port, held, now),
        }
    }

    fn answer_families(
        &mut self,
        client: u64,
        request: Request,
        port: &mut Option<&mut dyn Port>,
        held: bool,
        now: Instant,
    ) -> ControlFlow<Outcome, Request> {
        let request = self.answer_service(client, request, lend(port), now)?;
        let request = Self::answer_other_devices(request)?;
        let request = self.answer_home_assistant(request)?;
        let request = self.answer_software_sensors(request, lend(port), now)?;
        let request = self.answer_profiles(request, now)?;
        let request = self.answer_automation(request, lend(port), now)?;
        let request = self.answer_global_profiles(request, lend(port), now)?;
        let request = self.answer_overrides(request)?;
        let request = self.answer_alarms(request, lend(port), held, now)?;
        let request = self.answer_screen_and_sound(request)?;
        let request = self.answer_accounts_and_exports(request)?;
        self.answer_data_logs(client, request)
    }

    fn answer_service(
        &mut self,
        client: u64,
        request: Request,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::Subscribe => {
                if client != 0 {
                    self.first_octo(client);
                }
                Outcome {
                    broadcast: Vec::new(),
                    reply: self.snapshot(),
                }
            }
            Request::OpenOcto { .. } => {
                Outcome::failed(tr("Open a new connection to use another OCTO."))
            }
            Request::UseOcto { connection, serial } => {
                self.use_octo(client, connection, serial.as_deref())
            }
            Request::Quit => {
                self.quit = true;
                Outcome::done(Vec::new())
            }
            Request::SetIcon { .. } => Outcome::done(Vec::new()),
            Request::SetPageValues { pages } => {
                if self.page_values.get(&client) != Some(&pages) {
                    self.page_values.insert(client, pages);
                    self.rediscover |= self.old_scale_listing_changes();
                    self.note_old_scale_uses();
                }
                let mut reply = vec![Event::Done];
                if !self.rediscover {
                    reply.push(Event::HostSensors {
                        sensors: self.host_sensors.clone(),
                    });
                }
                Outcome {
                    broadcast: Vec::new(),
                    reply,
                }
            }
            Request::NewWebPassword => self.new_web_password(),
            Request::SetDeviceDescription { description } => self.set_description(description),
            Request::SetAquaeroName { serial, key, name } => {
                self.set_aquaero_name(serial, &key, &name)
            }
            Request::RememberOcto {
                serial,
                replacing,
                connection,
                review,
                reset,
            } => self.remember_octo(
                serial,
                selection::Asked {
                    replacing: replacing.as_deref(),
                    connection,
                    review: review.as_deref(),
                    reset: reset.as_deref(),
                },
                port,
                now,
            ),
            Request::RemoveOcto { serial, review } => self.remove_octo(&serial, review.as_deref()),
            Request::FollowAquaero { serial, replacing } => {
                self.follow_aquaero(serial, replacing.as_deref())
            }
            Request::SetService { settings } => self.set_service(settings),
            Request::SetSpeedScale { key, action } => self.set_speed_scale(key, action),
            Request::MarkPump { fan, pump } => self.mark_pump(fan, pump),
            request => return Continue(request),
        })
    }

    fn answer_other_devices(request: Request) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::SetLeakshieldFeed { .. } => Outcome::failed(tr("No LEAKSHIELD is available.")),
            Request::ReadAquaeroSettings { .. }
            | Request::SetAquaeroMode { .. }
            | Request::SetAquaeroAssignment { .. }
            | Request::SetAquaeroSharedAssignment { .. }
            | Request::SetAquaeroController { .. }
            | Request::SetAquaeroPreset { .. }
            | Request::SetAquaeroSharedPreset { .. }
            | Request::SetAquaeroSharedTarget { .. }
            | Request::SetAquaeroTarget { .. }
            | Request::SetAquaeroSharedPoint { .. }
            | Request::SetAquaeroSharedPointTemperature { .. }
            | Request::SetAquaeroPointTemperature { .. }
            | Request::SetAquaeroPoint { .. }
            | Request::SetAquaeroSoftware { .. }
            | Request::SetAquaeroStart { .. }
            | Request::SetAquaeroSource { .. }
            | Request::ApplyAquaeroSettings { .. }
            | Request::SaveAquaeroProfile { .. }
            | Request::LoadAquaeroProfile { .. }
            | Request::SetAquaeroClock { .. }
            | Request::ReadAquaeroNames { .. }
            | Request::WriteAquaeroNames { .. } => Outcome::failed(tr("No aquaero is available.")),
            Request::ReadAquaero4Names { .. } | Request::SetAquaero4Names { .. } => {
                Outcome::failed(tr("No aquaero 4 is available."))
            }
            Request::ReadD5NextSettings { .. }
            | Request::ReadD5NextNames { .. }
            | Request::SetD5NextNames { .. }
            | Request::CalibrateD5Next { .. }
            | Request::SetD5NextAlarmLimit { .. }
            | Request::SetD5NextSensors { .. }
            | Request::SetD5NextAlarms { .. }
            | Request::SetD5NextDisplay { .. }
            | Request::SwitchD5NextProfile { .. }
            | Request::KeepD5NextProfile { .. }
            | Request::SetD5NextLighting { .. }
            | Request::SetD5NextFan { .. }
            | Request::SetD5NextPump { .. } => Outcome::failed(tr("No D5 NEXT is available.")),
            Request::Farbwerk360Settings { .. } => {
                Outcome::failed(tr("No farbwerk 360 is available."))
            }
            Request::AquastreamXtSettings { .. } => {
                Outcome::failed(tr("No aquastream XT is available."))
            }
            Request::HighFlowSettings { .. } | Request::HighFlowVolume { .. } => {
                Outcome::failed(tr("No high flow NEXT is available."))
            }
            Request::ReadQuadroSettings { .. }
            | Request::ApplyQuadroSettings { .. }
            | Request::ReadQuadroNames { .. }
            | Request::ApplyQuadroNames { .. }
            | Request::ReadQuadroProfiles { .. }
            | Request::KeepQuadroProfile { .. }
            | Request::SwitchQuadroProfile { .. }
            | Request::SetQuadroLed { .. } => Outcome::failed(tr("No QUADRO is available.")),
            request => return Continue(request),
        })
    }

    fn answer_home_assistant(&mut self, request: Request) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::SetHomeAssistant { settings } => self.set_home_assistant(settings),
            Request::MakeWaterDifference { room, water } => {
                self.make_water_difference(&room, water)
            }
            Request::ResetHomeAssistantInput { id } => self.reset_remote_input(&id),
            Request::NewHomeAssistantKey => self.new_home_assistant_key(),
            Request::HomeAssistantPairing => self.home_assistant_pairing(),
            request => return Continue(request),
        })
    }

    fn answer_software_sensors(
        &mut self,
        request: Request,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> ControlFlow<Outcome, Request> {
        if let Some(refused) = self.unconfirmed_feed(&request) {
            return Break(refused);
        }
        Break(match request {
            Request::SetAquaeroFeeds {
                serial,
                before,
                after,
            } => self.set_aquaero_feeds(serial, before, after),
            Request::SetQuadroFeeds {
                target,
                before,
                after,
                wide,
            } => self.set_quadro_feeds(target, before, after, wide),
            Request::SetQuadroOverride {
                serial,
                channel,
                settings,
            } => self.set_quadro_override(&serial, channel, settings),
            Request::LinkQuadroOverride {
                serial,
                channel,
                name,
                input_offset,
                output_offset,
                output_scale,
            } => {
                let parts = [input_offset, output_offset, output_scale];
                self.link_quadro_override(&serial, channel, &name, parts)
            }
            Request::SetSoftwareSensor { sensor, source, .. } => {
                self.set_software_sensor(sensor, source, port, now)
            }
            Request::SetSoftwareSensorScale {
                sensor,
                scale,
                offset,
                ..
            } => self.set_software_scaling(sensor, SensorScaling { scale, offset }),
            request => return Continue(request),
        })
    }

    fn answer_profiles(&mut self, request: Request, now: Instant) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::RenameProfile { profile, name } => {
                let Some(device) = self.device.as_ref() else {
                    return Break(Outcome::failed(tr("No device is connected.")));
                };
                if let Err(message) = Self::check_profile(profile) {
                    return Break(Outcome::failed(message));
                }
                match device.profiles.rename(profile, &name) {
                    Ok(()) => Outcome::done(vec![Self::profiles_event(device)]),
                    Err(error) => Outcome::failed(trf("Cannot save the profile: {0}", &[&error])),
                }
            }
            Request::CopyFanToProfiles { .. } if self.alarms_pending() => {
                Outcome::failed(self.alarm_blocked())
            }
            Request::CopyFanToProfiles { fan, confirmed } => self.copy_fan(fan, confirmed),
            Request::SwitchProfile {
                profile,
                put_back: Some(ref shown),
                ..
            } => {
                if let Err(message) = self.still_shown(shown, Some(profile)) {
                    return Break(Outcome::failed(message));
                }
                return Continue(request);
            }
            Request::KeepDeviceSettings { shown } => {
                if let Err(message) = self.remote_settings(None, None) {
                    return Break(Outcome::failed(message));
                }
                if self.device.is_none() {
                    return Break(Outcome::failed(tr("No OCTO is connected.")));
                }
                if let Some(shown) = &shown
                    && let Err(message) = self.still_shown(shown, None)
                {
                    return Break(Outcome::failed(message));
                }
                if self.unresolved_profile().is_some() {
                    // i18n: a line of the event log
                    self.events.note(&tr(
                        "The OCTO keeps the settings it has, at the user's word.",
                    ));
                    self.cancel_device_profile();
                }
                Outcome::done(self.set_changed_notice(None, now))
            }
            request => return Continue(request),
        })
    }

    fn answer_automation(
        &mut self,
        request: Request,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::SetInputs { inputs, protocol }
                if older_window::too_old(protocol)
                    && older_window::inputs_lose(&self.config.play.inputs, &inputs) =>
            {
                Outcome::failed(older_window::refusal())
            }
            Request::SetInputs { inputs, .. } => self.set_inputs(inputs),
            Request::SetInput { id, value } => match self.set_input(&id, value, now) {
                Ok(()) => Outcome::done(Vec::new()),
                Err(message) => Outcome::failed(message),
            },
            Request::PressControl { input, control } => {
                match self.press_control(&input, &control, now) {
                    Ok(()) => Outcome::done(Vec::new()),
                    Err(message) => Outcome::failed(message),
                }
            }
            Request::SetVirtualSensors { sensors, protocol }
                if older_window::too_old(protocol)
                    && older_window::sensors_lose(&self.config.play.sensors, &sensors) =>
            {
                Outcome::failed(older_window::refusal())
            }
            Request::SetVirtualSensors { sensors, .. } => self.set_virtual_sensors(sensors),
            Request::SetActions { actions, protocol }
                if older_window::too_old(protocol)
                    && older_window::actions_lose(&self.config.play.actions, &actions) =>
            {
                Outcome::failed(older_window::refusal())
            }
            Request::SetActions { actions, protocol } => {
                self.set_actions(actions, older_window::too_old(protocol))
            }
            Request::PlaySound { sound } => {
                if crate::sounds::NAMES.contains(&crate::sounds::current(&sound)) {
                    let action = Action::Sound {
                        sound: sound.clone(),
                    };
                    self.doer.tell_failures_again(&action, "");
                    self.doer.sound(&sound);
                    Outcome::done(Vec::new())
                } else {
                    Outcome::failed(tr("There is no such sound."))
                }
            }
            Request::RunAction { index } => {
                let index = index as usize;
                if index >= self.config.play.actions.len() {
                    return Break(Outcome::failed(tr("There is no such output action.")));
                }
                if !self.running().outputs {
                    return Break(Outcome::failed(tr("The output actions are switched off.")));
                }
                let time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs());
                self.runtime.ran(index, time);
                let action = &self.config.play.actions[index];
                self.doer.tell_failures_again(&action.action, &action.name);
                let (mut events, refused) = self.run_action(index, 1.0, time, port, now);
                events.push(self.actions_event());
                match refused {
                    None => Outcome::done(events),
                    Some(message) => Outcome {
                        broadcast: events,
                        ..Outcome::failed(message)
                    },
                }
            }
            Request::TestBlock {
                sensor,
                action,
                block,
            } => {
                let action = action.map(|index| index as usize);
                if self
                    .runtime
                    .test(&self.config.play, sensor.as_deref(), action, block)
                {
                    Outcome::done(Vec::new())
                } else {
                    Outcome::failed(tr("There is no such data source block."))
                }
            }
            request => return Continue(request),
        })
    }

    fn answer_global_profiles(
        &mut self,
        request: Request,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::SetGlobalProfiles { profiles } => self.set_global_profiles(profiles),
            Request::SwitchGlobalProfile {
                profile,
                again,
                ask,
            } => {
                let risks = ask.then(|| self.slowed_by_global(profile, again));
                if let Some(risks) = risks.filter(|risks| !risks.is_empty()) {
                    return Break(Outcome {
                        reply: vec![Event::ProfileAlarms { profile, risks }, Event::Done],
                        ..Outcome::default()
                    });
                }
                let chosen = if again { Chosen::Again } else { Chosen::Hand };
                match self.switch_global(profile, chosen, port, now) {
                    Ok(events) => Outcome::done(events),
                    Err(message) => Outcome::failed(message),
                }
            }
            Request::RemoveGlobalProfile { profile } => self.remove_global_profile(profile, now),
            Request::SetHotkeys { hotkeys } => self.set_hotkeys(hotkeys),
            Request::RenameOverviewPage { from, to } => self.rename_overview_page(&from, &to),
            Request::PressHotkey { hotkey } => self.press_hotkey(&hotkey, port, now),
            Request::BindHotkeys => {
                if self.config.play.hotkeys.is_empty() {
                    Outcome::failed(tr("There are no hotkeys to ask the desktop for."))
                } else {
                    Outcome::done(Vec::new())
                }
            }
            request => return Continue(request),
        })
    }

    fn answer_overrides(&mut self, request: Request) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::SetOverride {
                fan,
                settings,
                confirmed,
            } => self.set_override(fan, settings, confirmed),
            Request::SetStripOverride { strip, settings } => {
                self.set_strip_override(strip, settings)
            }
            Request::LinkStripOverride { strip } => self.link_strip_override(strip),
            Request::LinkOverride {
                fan,
                input_offset,
                output_offset,
                output_scale,
                confirmed,
            } => self.link_override(fan, [input_offset, output_offset, output_scale], confirmed),
            request => return Continue(request),
        })
    }

    fn answer_alarms(
        &mut self,
        request: Request,
        port: Option<&mut dyn Port>,
        held: bool,
        now: Instant,
    ) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::ReadState => self.recover_state(None, port),
            Request::ConfirmState { recovery } => self.recover_state(Some(recovery), port),
            Request::ResolveAlarm {
                recovery,
                switch_on,
            } => self.resolve_alarm(port, recovery, switch_on),
            Request::ForgetAlarms { alarms, confirmed } => {
                self.forget_alarms(alarms, confirmed, port, held, now)
            }
            request => return Continue(request),
        })
    }

    fn answer_screen_and_sound(&mut self, request: Request) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::SetScreenArea { led, area } => self.set_screen_area(led, area),
            Request::ShareScreen { on } => self.share_screen(on),
            Request::SetSoundSource { led, source } => self.set_sound_source(led, 0, source),
            Request::SetSoundInput { led, slot, source } => {
                self.set_sound_source(led, slot, source)
            }
            request => return Continue(request),
        })
    }

    fn answer_accounts_and_exports(&mut self, request: Request) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::SetAccounts { accounts } => self.set_accounts(accounts),
            Request::TestAccount { kind, name } => self.test_account(kind, &name),
            Request::ExportLogCsv {
                log,
                from,
                to,
                path,
                columns,
                time,
            } => self.export_log(&log, from, to, path, move |files, path| {
                files.export_csv(path, from, to, &columns, time)
            }),
            Request::ExportLogData {
                log,
                value,
                time,
                from,
                to,
                path,
                format,
                name,
                unit,
                factor,
                offset,
            } => {
                let file = Exported {
                    name: if name.is_empty() { value.clone() } else { name },
                    log: log.clone(),
                    value,
                    unit,
                    scale: (factor, offset),
                };
                self.export_log(&log, from, to, path, move |files, path| {
                    file.write(files, from, to, path, format, time)
                })
            }
            Request::ExportChart {
                path,
                format,
                name,
                layout,
                time,
                comma,
                series,
            } => {
                let file = ChartFile {
                    format,
                    layout,
                    time,
                    name,
                    comma,
                    held: self.held_units(),
                };
                self.export_chart(path, series, move |logs, path, series| {
                    file.write(logs, path, series)
                })
            }
            Request::SetExports { exports, protocol }
                if older_window::too_old(protocol)
                    && older_window::exports_lose(&self.config.exports, &exports) =>
            {
                Outcome::failed(older_window::refusal())
            }
            Request::SetExports { exports, .. } => self.set_exports(exports),
            request => return Continue(request),
        })
    }

    fn export_log(
        &mut self,
        log: &str,
        from: u64,
        to: u64,
        path: std::path::PathBuf,
        write: impl FnOnce(&LogFiles, &std::path::Path) -> io::Result<()> + Send + 'static,
    ) -> Outcome {
        if to < from {
            return Outcome::failed(tr("That is not a stretch of the log."));
        }
        self.export_logs(vec![log.to_string()], path, move |logs, path| {
            logs.first().map_or(Ok(()), |(_, files)| write(files, path))
        })
    }

    fn export_chart(
        &mut self,
        path: std::path::PathBuf,
        series: Vec<logfile::ChartSeries>,
        write: impl FnOnce(
            &[(String, LogFiles)],
            &std::path::Path,
            &[logfile::ChartSeries],
        ) -> io::Result<()>
        + Send
        + 'static,
    ) -> Outcome {
        if series.iter().any(|one| one.to < one.from) {
            return Outcome::failed(tr("That is not a stretch of the log."));
        }
        let mut logs: Vec<String> = Vec::new();
        for one in &series {
            if !logs.contains(&one.log) {
                logs.push(one.log.clone());
            }
        }
        self.export_logs(logs, path, move |logs, path| write(logs, path, &series))
    }

    fn export_logs(
        &mut self,
        logs: Vec<String>,
        path: std::path::PathBuf,
        write: impl FnOnce(&[(String, LogFiles)], &std::path::Path) -> io::Result<()> + Send + 'static,
    ) -> Outcome {
        if logs.is_empty() || logs.iter().any(|log| !self.logs.contains(log)) {
            return Outcome::failed(tr("There is no such data log."));
        };
        if !path.is_absolute() {
            return Outcome::failed(trf(
                "Cannot write {0}: {1}",
                &[
                    &path.display(),
                    &tr("the path is not a full one, beginning with /"),
                ],
            ));
        }
        if self.exporting.len() >= 2
            || self.automatic.writing(&path)
            || self.exporting.iter().any(|export| export.path == path)
        {
            return Outcome::failed(tr(
                "An export is already writing this file or two exports are running. Try again when one finishes.",
            ));
        }
        let mut files = Vec::new();
        for log in logs {
            match self.logs.read(&log) {
                Ok(read) => files.push((log, read)),
                Err(message) => return Outcome::failed(message),
            }
        }
        let written = path.clone();
        let unfinished = Unfinished::default();
        let writing = Arc::clone(&unfinished);
        let thread = std::thread::Builder::new()
            .name(EXPORT_THREAD.into())
            .spawn(move || {
                let files = files
                    .into_iter()
                    .map(|(log, read)| Ok((log, read.recv()?)))
                    .collect::<Result<Vec<_>, std::sync::mpsc::RecvError>>()
                    .map_err(|_| io::Error::other(crate::storage::stopped()))?;
                write_whole(&written, &writing, |path| write(&files, path))
            });
        match thread {
            Ok(thread) => {
                self.exporting.push(Running {
                    path,
                    thread,
                    unfinished,
                });
                Outcome::done(Vec::new())
            }
            Err(error) => Outcome::failed(trf(
                "Cannot write {0}: {1}",
                &[&crate::portal::outside(&path).display(), &error],
            )),
        }
    }

    fn answer_data_logs(&mut self, client: u64, request: Request) -> ControlFlow<Outcome, Request> {
        Break(match request {
            Request::SetLogs { logs } => self.set_logs(client, logs),
            Request::ClearLog { log } => self.erase(client, log, None),
            Request::DeleteLogData {
                log,
                value,
                from,
                to,
            } => self.erase(client, log, Some((value, from, to))),
            Request::DescribeLogValue { query, log, value } => {
                self.read_log(client, &log, Read::Held { query, value }, None)
            }
            Request::QueryLog {
                query,
                log,
                values,
                from,
                to,
                points,
                replaces,
            } => {
                if values.len() > MOST_VALUES || to < from {
                    return Break(Outcome::failed(tr("That is not a stretch of the log.")));
                }
                let read = Read::Series {
                    query,
                    values,
                    from,
                    to,
                    points: points as usize,
                };
                self.read_log(client, &log, read, replaces)
            }
            request => return Continue(request),
        })
    }

    pub(super) fn answer_device_writes(
        &mut self,
        request: Request,
        port: Option<&mut dyn Port>,
        held: bool,
        now: Instant,
    ) -> Outcome {
        if !matches!(
            request,
            Request::ApplyOcto { .. }
                | Request::SetName { .. }
                | Request::SetSettings { .. }
                | Request::EditOcto { .. }
                | Request::WriteSettings { .. }
                | Request::SaveProfile { .. }
                | Request::SwitchProfile { .. }
        ) {
            return Outcome::failed(NOT_FOR_A_DEVICE.to_string());
        }
        if held {
            // i18n: why a change to the device is refused for now
            return Outcome::failed(tr(
                "Not sent: the OCTO's last status report was short or showed firmware below 1000.",
            ));
        }
        let Some(port) = port else {
            return Outcome::failed(tr("No device is connected."));
        };
        let mut back = self.alarms_back(port);
        if self.alarms_pending() {
            return Outcome {
                broadcast: back,
                ..Outcome::failed(self.alarm_blocked())
            };
        }
        let Some(device) = self.device.as_ref() else {
            return Outcome::failed(tr("No device is connected."));
        };
        if matches!(request, Request::ApplyOcto { .. } | Request::SetName { .. }) {
            let mut outcome = self.apply_octo(request, None, port, now);
            outcome.broadcast.splice(..0, back);
            return outcome;
        }
        if let Request::SwitchProfile {
            profile,
            put_back: Some(shown),
            ..
        } = &request
            && let Err(message) = self.still_shown(shown, Some(*profile))
        {
            return Outcome {
                broadcast: back,
                ..Outcome::failed(message)
            };
        }
        let before = device.settings.clone();
        let names = device.names.clone();
        let switches = matches!(request, Request::SwitchProfile { .. });
        let replaces = matches!(request, Request::WriteSettings { .. });
        let mut warned = None;
        let mut passed = None;
        let mut unsaved = None;
        let mut pump_lines = Vec::new();
        let answer = if let Request::SwitchProfile {
            profile,
            alarm_now,
            put_back,
        } = request
        {
            let restoring = put_back.is_some();
            let next = match self.switch_settings(device, profile, put_back.as_ref()) {
                Ok(next) => next,
                Err(message) => {
                    return Outcome {
                        broadcast: back,
                        ..Outcome::failed(message)
                    };
                }
            };
            if next.is_none()
                && self
                    .unresolved_profile()
                    .is_some_and(|notice| notice.last || notice.profile == profile)
            {
                // The question about other settings stays until it is answered.
                back.extend(Self::settings_events(device));
                back.extend(self.show_question_again(now));
                return Outcome::done(back);
            }
            if let Some(next) = &next {
                let risks = alarms_raised_at_once(&before, next, self.reading.0.as_ref());
                let slowed = self.pumps_slowed(device, next);
                let tops = if restoring {
                    self.pump_tops(device, next)
                } else {
                    Vec::new()
                };
                let told = put_back.as_ref().is_some_and(|shown| {
                    !guard::unseen_floor(&shown.notice.lowers, &slowed)
                        && !guard::unseen_floor(&shown.notice.tops, &tops)
                });
                if alarm_now || told {
                    pump_lines = if restoring {
                        self.pumps_put_back(device, next)
                    } else {
                        Vec::new()
                    };
                    warned = Some((profile, risks));
                } else if restoring || !(risks.is_empty() && slowed.is_empty()) {
                    let mut lines = guard::lowered_power(&slowed, &device.names);
                    lines.extend(coldplate_ipc::top_lines(&tops, &|fan| {
                        Fan::from_number(usize::from(fan))
                            .map(|fan| device.names.get(NameSlot::Fan(fan)))
                            .unwrap_or_default()
                    }));
                    if !risks.is_empty() && !restoring {
                        // i18n: a line of the question before a device profile is loaded; the alarms follow
                        lines.push(tr("This profile would act on the signal output at once."));
                        lines.extend(risks.iter().map(ToString::to_string));
                    }
                    return Outcome {
                        broadcast: back,
                        reply: vec![
                            Event::ProfileAlarms {
                                profile,
                                risks: lines,
                            },
                            Event::Done,
                        ],
                    };
                }
            }
            self.pending_profiles.remove(&device.info.serial);
            self.pending_profiles.remove("");
            if let Err(message) = self.look_before_switching(port, true, &mut back) {
                return Outcome {
                    broadcast: back,
                    ..Outcome::failed(message)
                };
            }
            if let Some(next) = &next {
                self.raise_before_write(next, port);
            }
            let Some(device) = self.device.as_mut() else {
                return Outcome::failed(tr("No OCTO is connected."));
            };
            if let Some(next) = next {
                if restoring {
                    passed = device.lift_change_hold(&mut self.held_saves);
                } else {
                    unsaved = Self::unsaved_before(device, &next);
                }
                Self::write_settings(device, port, next, Keeping::Needed)
                    .map_err(|error| error.recover(self, port, passed.take(), &mut back))
            } else {
                Ok(Self::settings_events(device))
            }
        } else {
            self.handle_device_request(request, port, &mut back)
        };
        match answer {
            Ok(answered) => {
                let Some(device) = self.device.as_mut() else {
                    return Outcome::failed(tr("No OCTO is connected."));
                };
                let mut events = back;
                events.extend(answered);
                let wrote = device.settings != before;
                if wrote {
                    device.owe_save(now);
                    self.renew_question(&before, &names);
                }
                for line in pump_lines.iter().filter(|_| wrote) {
                    self.events
                        .note_as(coldplate_ipc::Category::Warning.name(), line);
                }
                if let Some((profile, risks)) = warned.filter(|_| wrote) {
                    self.warn_profile_alarms(profile, &risks);
                }
                if replaces {
                    self.cancel_device_profile();
                }
                if let Some(wrote) = passed {
                    events = self.passed_change_hold(wrote, events);
                }
                if switches {
                    if wrote {
                        self.keep_last();
                    }
                    events.extend(self.set_changed_notice(None, now));
                    events.extend(self.note_replaced(unsaved.filter(|_| wrote)));
                }
                Outcome::done(events)
            }
            Err(message) => Outcome {
                broadcast: back,
                ..Outcome::failed(message)
            },
        }
    }

    fn set_software_sensor(
        &mut self,
        sensor: u8,
        source: Option<String>,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Outcome {
        let Some(sensor) = SoftwareSensor::from_number(usize::from(sensor)) else {
            return Outcome::failed(trf("There is no software sensor {0}.", &[&sensor]));
        };
        if let Some(problem) = source.as_deref().and_then(values::feed_problem) {
            return Outcome::failed(problem);
        }
        let host = match &source {
            None => None,
            Some(id) => match self.host_sensors.iter().find(|host| &host.id == id) {
                Some(host) => Some(host.clone()),
                None => {
                    return Outcome::failed(trf(
                        "This machine has no sensor {0}.",
                        &[&in_quotes(id)],
                    ));
                }
            },
        };

        let rename = host
            .filter(|_| port.is_some() && !self.alarms_pending())
            .and_then(|host| {
                let device = self.device.as_ref().filter(|device| !device.save_held)?;
                let name: String = host
                    .name
                    .chars()
                    .filter(|c| (' '..='~').contains(c))
                    .take(MAX_NAME_LEN)
                    .collect();
                let slot = NameSlot::SoftwareSensor(sensor);
                (device.names.get(slot) != name).then(|| (slot.to_string(), name))
            });
        let selection = |session: &Self| {
            let mut changed = session.config.clone();
            if changed.software_sensors[sensor.index()] != source {
                changed.software_scaling[sensor.index()] = SensorScaling::NONE;
            }
            changed.software_sensors[sensor.index()] = source.clone();
            changed
        };
        let renamed = rename.is_some();
        let mut broadcast = Vec::new();
        if let (Some((slot, name)), Some(port)) = (rename, port) {
            let mut proposed = selection(self);
            if let Err(message) = self
                .check_change(&mut proposed)
                .and_then(|()| self.save_config(&self.config))
            {
                return Outcome::failed(message);
            }
            let mut outcome =
                self.apply_octo(Request::SetName { slot, name }, Some(&proposed), port, now);
            if let [Event::Failed { message }] = outcome.reply.as_mut_slice() {
                // i18n: {0} explains why the OCTO name could not be saved
                *message = trf(
                    "The source is unchanged. Check the name before choosing the source again. {0}",
                    &[message],
                );
                return outcome;
            }
            broadcast = outcome.broadcast;
        }

        self.remember_software_units(now);
        if let Err(message) = self.commit(selection(self)) {
            let message = if renamed {
                // i18n: {0} explains why the computer could not save the source
                trf(
                    "The OCTO saved the name. The source is unchanged. {0}",
                    &[&message],
                )
            } else {
                message
            };
            return Outcome {
                broadcast,
                ..Outcome::failed(message)
            };
        }
        self.remember_software_units(now);
        broadcast.insert(0, self.software_sensors_event());
        Outcome::done(broadcast)
    }
}

/// An export that a thread of its own writes.
pub(super) struct Running {
    pub(super) path: PathBuf,
    pub(super) thread: std::thread::JoinHandle<io::Result<()>>,
    unfinished: Unfinished,
}

impl Running {
    /// Leaves nothing behind when the service cannot wait for the end.
    pub(super) fn give_up(self) -> PathBuf {
        if let Some(beside) = &*self
            .unfinished
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            let _ = fs::remove_file(beside);
        }
        self.path
    }
}

/// The file that is written until an export is whole.
type Unfinished = Arc<Mutex<Option<PathBuf>>>;

/// Makes a new file in the folder of `path`, and never touches one that is there.
fn beside(path: &Path) -> io::Result<PathBuf> {
    for number in 1..100 {
        let new = path.with_file_name(format!(".coldplate-export-{number}.unfinished"));
        match fs::File::create_new(&new) {
            Ok(_) => return Ok(new),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Gives the file its name only once it is whole. When that fails, what was there stays as it was.
fn write_whole(
    path: &Path,
    unfinished: &Unfinished,
    write: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    // Behind a link, the file itself is replaced and the link stays.
    let there = match fs::symlink_metadata(path) {
        Ok(_) => Some(fs::canonicalize(path)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let old = there.as_ref().map(fs::metadata).transpose()?;
    let path = there.as_deref().unwrap_or(path);
    if old.as_ref().is_some_and(|old| !old.is_file()) {
        // A device or a pipe holds nothing that could be lost.
        return write(path);
    }
    if old.is_some() {
        // A file that must not be written must not be replaced either.
        fs::OpenOptions::new().write(true).open(path)?;
    }
    let new = beside(path)?;
    *unfinished.lock().unwrap_or_else(PoisonError::into_inner) = Some(new.clone());
    let written = write(&new).and_then(|()| {
        if let Some(old) = old {
            fs::set_permissions(&new, old.permissions())?;
        }
        fs::rename(&new, path)
    });
    let mut unfinished = unfinished.lock().unwrap_or_else(PoisonError::into_inner);
    *unfinished = None;
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

struct Exported {
    log: String,
    value: String,
    name: String,
    unit: String,
    scale: (f64, f64),
}

impl Exported {
    fn write(
        &self,
        files: &LogFiles,
        from: u64,
        to: u64,
        path: &std::path::Path,
        format: LogFile,
        time_format: logfile::CsvTime,
    ) -> io::Result<()> {
        use std::io::Write as _;
        let mut out = io::BufWriter::new(fs::File::create(path)?);
        let (factor, offset) = self.scale;
        let shown = |reading: f64| crate::datalog::shown(reading * factor + offset);
        match format {
            LogFile::Csv => {
                out.write_all(
                    logfile::csv_heading([logfile::csv_column(&self.name, &self.unit)]).as_bytes(),
                )?;
                files.readings(&self.value, from, to, |time, reading| {
                    writeln!(
                        out,
                        "{},{}",
                        crate::datalog::csv_time(time, time_format),
                        shown(reading)
                    )
                })?;
            }
            LogFile::Xml => {
                out.write_all(logfile::xml_begin(from, to).as_bytes())?;
                out.write_all(
                    logfile::xml_series(&self.log, &self.value, &self.name, &self.unit).as_bytes(),
                )?;
                files.readings(&self.value, from, to, |time, reading| {
                    out.write_all(logfile::xml_value(time, shown(reading)).as_bytes())
                })?;
                out.write_all(logfile::XML_SERIES_END.as_bytes())?;
                out.write_all(logfile::XML_END.as_bytes())?;
            }
        }
        out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_that_fails_leaves_the_folder_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.csv");
        let strange = dir.path().join(".coldplate-export-1.unfinished");
        fs::write(&strange, "not ours").unwrap();
        let save = |path: &Path, text: &str, works: bool| {
            write_whole(path, &Unfinished::default(), |path| {
                fs::write(path, text)?;
                if works {
                    Ok(())
                } else {
                    Err(io::ErrorKind::StorageFull.into())
                }
            })
        };
        let names = || fs::read_dir(dir.path()).unwrap().count();
        assert!(save(&path, "half", false).is_err());
        assert_eq!(names(), 1);
        save(&path, "whole", true).unwrap();
        assert!(save(&path, "half", false).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "whole");

        let link = dir.path().join("link.csv");
        std::os::unix::fs::symlink("log.csv", &link).unwrap();
        assert!(save(&link, "half", false).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "whole");
        save(&link, "new", true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&strange).unwrap(), "not ours");
        assert_eq!(names(), 3);

        let mut access = fs::metadata(&path).unwrap().permissions();
        access.set_readonly(true);
        fs::set_permissions(&path, access).unwrap();
        // The root user may write it all the same.
        if fs::OpenOptions::new().write(true).open(&path).is_err() {
            assert!(save(&path, "other", true).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        }
    }
}
