use std::io;
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{
    Action, ChangedNotice, Deed, DeviceInfo, Event, GlobalProfiles, PumpFloor, RestartChoice,
    ShownNotice,
};
use coldplate_proto::octo::{
    CurvePoint, Fan, NameSlot, Names, Override, Setting, Settings, Status, TemperatureSensor,
    alarms_raised_at_once,
};

use super::writes::Keeping;
use super::{
    Device, MOST_DEEDS, MOST_NAME_LEN, MOST_OF_A_KIND, Outcome, Port, Session, in_quotes, name_ok,
};
use crate::effects::{Note, Shown};
use crate::guard;
use crate::profiles::{self, PROFILE_COUNT, ProfileStore};

const PUT_BACK_LIMIT: usize = 3;
pub(super) const PUT_BACK_SPAN: Duration = Duration::from_secs(600);

pub(super) fn fan_settings(fan: Fan) -> impl Iterator<Item = Setting> {
    let each: [fn(Fan) -> Setting; 16] = [
        Setting::HoldMinimumPower,
        Setting::StartBoost,
        Setting::MinimumPower,
        Setting::MaximumPower,
        Setting::FallbackPower,
        Setting::ChartMaximumSpeed,
        Setting::Mode,
        Setting::PowerPreset,
        Setting::Source,
        Setting::TargetTemperature,
        Setting::FactorP,
        Setting::FactorI,
        Setting::FactorD,
        Setting::ResetTime,
        Setting::Hysteresis,
        Setting::StartupTemperature,
    ];
    each.into_iter()
        .map(move |setting| setting(fan))
        .chain(CurvePoint::all().flat_map(move |point| {
            [
                Setting::CurveTemperature(fan, point),
                Setting::CurvePower(fan, point),
            ]
        }))
}

pub(super) enum ProfileAnswer {
    Shown(Settings, Names),
    Withdrawn,
}

impl Session {
    pub(super) fn global_profiles_event(&self) -> Event {
        Event::GlobalProfiles {
            profiles: self.config.play.profiles.clone(),
            active: self.active_profile,
            status: self.profile_status(),
        }
    }

    pub(super) fn set_global_profiles(&mut self, profiles: GlobalProfiles) -> Outcome {
        use coldplate_ipc::RuleCondition;
        let count = profiles.profiles.len();
        let profiles_ok = (GlobalProfiles::COUNT..=GlobalProfiles::MOST).contains(&count)
            && profiles.has(profiles.default_profile)
            && profiles.profiles.iter().all(|profile| {
                profile.name.chars().count() <= MOST_NAME_LEN
                    && profile.colour.is_none_or(|colour| colour <= 0xFF_FFFF)
                    && profile.actions.len() <= MOST_DEEDS
                    && profile
                        .actions
                        .iter()
                        .all(|deed| Self::deed_ok(deed, &profiles, false))
            })
            && profiles.rules.len() <= MOST_OF_A_KIND
            && profiles.rules.iter().all(|rule| {
                profiles.has(rule.profile)
                    && rule.conditions.len() <= 16
                    && rule.conditions.iter().all(|condition| match condition {
                        RuleCondition::Compare {
                            value,
                            than,
                            to,
                            delay,
                            band,
                            release,
                            ..
                        } => {
                            value.len() <= 200
                                && than.is_finite()
                                && to.is_finite()
                                && *delay <= 86_400
                                && band.is_finite()
                                && *band >= 0.0
                                && *release <= 86_400
                        }
                        RuleCondition::Process { name, .. } => name.len() <= 200,
                        RuleCondition::Time { from, to, days } => {
                            *from < RuleCondition::DAY && *to <= RuleCondition::DAY && *days < 128
                        }
                        RuleCondition::Interval {
                            total,
                            start,
                            active,
                        } => [total, start, active]
                            .iter()
                            .all(|seconds| **seconds <= RuleCondition::LONGEST_INTERVAL),
                    })
            });
        if !profiles_ok {
            return Outcome::failed(tr("The global profiles are not set up sensibly."));
        }
        if count < self.config.play.profiles.profiles.len() {
            return Outcome::failed(tr(
                "A global profile is taken away on its own, not with others.",
            ));
        }
        let mut changed = self.config.clone();
        changed.play.profiles = profiles;
        match self.commit_play(changed) {
            Ok(()) => {
                self.runtime.start_rounds_over();
                let profiles = &self.config.play.profiles;
                if profiles.has(self.active_profile) {
                    let active = &profiles.profiles[usize::from(self.active_profile) - 1];
                    self.pending_profiles.retain(|target| {
                        active.actions.iter().any(|deed| {
                            matches!(deed, Deed::DeviceProfile { serial, .. } if serial == target)
                        })
                    });
                }
                Outcome::done(vec![self.global_profiles_event()])
            }
            Err(message) => Outcome::failed(message),
        }
    }

    pub(super) fn rename_overview_page(&mut self, from: &str, to: &str) -> Outcome {
        if !name_ok(from) || !name_ok(to) {
            return Outcome::failed(tr("An overview page needs a name."));
        }
        fn rename<'a>(actions: impl Iterator<Item = &'a mut Deed>, from: &str, to: &str) -> bool {
            let mut renamed = false;
            for deed in actions {
                if let Deed::DesktopPage { page } | Deed::ShowPage { page } = deed
                    && page == from
                {
                    to.clone_into(page);
                    renamed = true;
                }
            }
            renamed
        }
        let mut changed = self.config.clone();
        let profiles = &mut changed.play.profiles.profiles;
        let in_profiles = rename(
            profiles.iter_mut().flat_map(|profile| &mut profile.actions),
            from,
            to,
        );
        let hotkeys = &mut changed.play.hotkeys;
        let in_hotkeys = rename(
            hotkeys.iter_mut().flat_map(|hotkey| &mut hotkey.actions),
            from,
            to,
        );
        if from == to || !(in_profiles || in_hotkeys) {
            return Outcome::done(Vec::new());
        }
        if let Err(message) = self.save_config(&changed) {
            return Outcome::failed(message);
        }
        self.config = changed;
        let mut events = Vec::new();
        if in_profiles {
            events.push(self.global_profiles_event());
        }
        if in_hotkeys {
            events.push(self.hotkeys_event());
        }
        Outcome::done(events)
    }

    pub(super) fn remove_global_profile(&mut self, profile: u8, now: Instant) -> Outcome {
        let profiles = &self.config.play.profiles;
        if !profiles.has(profile) {
            return Outcome::failed(trf("There is no global profile {0}.", &[&profile]));
        }
        if usize::from(profile) <= GlobalProfiles::COUNT {
            return Outcome::failed(tr("The first four global profiles stay."));
        }
        let mut changed = self.config.clone();
        changed.play.profiles.remove(profile);
        for hotkey in &mut changed.play.hotkeys {
            hotkey.actions.retain_mut(|deed| match deed {
                Deed::GlobalProfile { profile: loaded } => {
                    match GlobalProfiles::renumbered(*loaded, profile) {
                        Some(number) => {
                            *loaded = number;
                            true
                        }
                        None => false,
                    }
                }
                _ => true,
            });
        }
        for action in &mut changed.play.actions {
            if let Action::SwitchProfile { profile: loaded } = &mut action.action {
                match GlobalProfiles::renumbered(*loaded, profile) {
                    Some(number) => *loaded = number,
                    None => action.action = Action::None,
                }
            }
        }
        if let Err(message) = self.commit_play(changed) {
            return Outcome::failed(message);
        }
        self.active_profile = GlobalProfiles::renumbered(self.active_profile, profile).unwrap_or(0);
        if self.active_profile == 0 {
            self.pending_profiles.clear();
        }
        let chosen = GlobalProfiles::renumbered(self.state.stored.profile, profile).unwrap_or(0);
        if chosen != self.state.stored.profile {
            self.state.stored.profile = chosen;
            self.state.touch(now);
        }
        self.rules_met.clear();
        Outcome::done(vec![
            self.global_profiles_event(),
            self.hotkeys_event(),
            self.actions_event(),
        ])
    }

    pub(super) fn keep_profiles(
        &self,
        info: &DeviceInfo,
        settings: &Settings,
        names: &Names,
        profiles: &ProfileStore,
    ) -> io::Result<()> {
        if !self.state.holds_settings() && !self.state.stored.alarms_off.contains_key(&info.serial)
        {
            match profiles::keep_baseline(
                &self.folders.baselines,
                &info.serial,
                info.firmware,
                settings.as_report(),
                names.as_report(),
            ) {
                Ok(false) => {}
                // i18n: a line of the event log; {0} is a firmware version number
                Ok(true) => self.events.note(&trf(
                    "Kept a copy of the OCTO's settings and names as found (firmware {0}).",
                    &[&info.firmware],
                )),
                // i18n: a line of the event log; {0} says what went wrong
                Err(error) => self.events.note(&trf(
                    "Cannot keep a copy of the OCTO's settings: {0}",
                    &[&error],
                )),
            }
            for profile in 1..=PROFILE_COUNT {
                if profiles.load(profile)?.is_none() {
                    profiles.save(profile, Self::as_profile(settings, profile).as_report())?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn changed_notice(&self) -> Option<&ChangedNotice> {
        let device = self.device.as_ref()?;
        if matches!(
            self.profile_answers.get(&device.info.serial),
            Some(ProfileAnswer::Withdrawn)
        ) {
            return None;
        }
        self.unresolved_profile()
    }

    fn answer_matches(&self, device: &Device) -> bool {
        matches!(
            self.profile_answers.get(&device.info.serial),
            Some(ProfileAnswer::Shown(settings, names))
                if *settings == device.settings && *names == device.names
        )
    }

    pub(super) fn unresolved_profile(&self) -> Option<&ChangedNotice> {
        let device = self.device.as_ref()?;
        self.state
            .stored
            .devices
            .get(&device.info.serial)?
            .notice
            .as_ref()
    }

    pub(super) fn resume_question(&mut self) {
        let Some(device) = &self.device else { return };
        let Some(notice) = self.unresolved_profile() else {
            return;
        };
        if device.save_held
            || device.save_at.is_some()
            || self.parked_saves.contains_key(&device.info.serial)
            || (!notice.last
                && device.settings.get(Setting::ActiveProfile) != i32::from(notice.profile))
        {
            return;
        }
        self.profile_answers
            .entry(device.info.serial.clone())
            .and_modify(|answer| {
                if let ProfileAnswer::Shown(settings, names) = answer
                    && *settings == device.settings
                {
                    names.clone_from(&device.names);
                }
            })
            .or_insert_with(|| ProfileAnswer::Shown(device.settings.clone(), device.names.clone()));
    }

    pub(super) fn renew_question(&mut self, settings: &Settings, names: &Names) {
        if let Some(device) = &self.device
            && let Some(answer) = self.profile_answers.get_mut(&device.info.serial)
            && matches!(answer, ProfileAnswer::Shown(old, called) if old == settings && called == names)
        {
            *answer = ProfileAnswer::Shown(device.settings.clone(), device.names.clone());
        }
    }

    pub(super) fn retire_question(&mut self) -> Vec<Event> {
        let Some(device) = &self.device else {
            return Vec::new();
        };
        if !matches!(
            self.profile_answers.get(&device.info.serial),
            Some(ProfileAnswer::Shown(..))
        ) || self.answer_matches(device)
        {
            return Vec::new();
        }
        if device.save_held
            || device.save_at.is_some()
            || self.parked_saves.contains_key(&device.info.serial)
        {
            self.profile_answers.remove(&device.info.serial);
            return Vec::new();
        }
        self.profile_answers
            .insert(device.info.serial.clone(), ProfileAnswer::Withdrawn);
        vec![Event::DeviceChanged { notice: None }]
    }

    pub(super) fn still_shown(
        &self,
        shown: &ShownNotice,
        profile: Option<u8>,
    ) -> Result<(), String> {
        let Some(device) = &self.device else {
            return Err(tr("No OCTO is connected."));
        };
        if device.info.serial == shown.serial
            && self.answer_matches(device)
            && self
                .changed_notice()
                .is_some_and(|notice| notice.is_shown_as(&shown.notice))
            && profile.is_none_or(|profile| {
                profile == shown.notice.profile
                    && (self.changed_notice().is_some_and(|notice| notice.last)
                        || device.settings.get(Setting::ActiveProfile) == i32::from(profile))
            })
        {
            return Ok(());
        }
        // i18n: why an answer to the question about the OCTO's changed settings is refused
        Err(tr(
            "Nothing changed: the question about the OCTO's settings is no longer the one shown. Review it again.",
        ))
    }

    pub(super) fn set_changed_notice(
        &mut self,
        notice: Option<ChangedNotice>,
        now: Instant,
    ) -> Vec<Event> {
        let Some(device) = self.device.as_mut() else {
            return Vec::new();
        };
        if notice.is_none() {
            device.told = None;
        }
        let seen = self
            .state
            .stored
            .devices
            .entry(device.info.serial.clone())
            .or_default();
        if seen.notice == notice {
            return Vec::new();
        }
        let held = device.save_held
            || device.held_by_change.is_some()
            || self.parked_saves.contains_key(&device.info.serial);
        if notice.is_none() || (seen.notice.is_some() && held) {
            self.profile_answers.remove(&device.info.serial);
        } else {
            self.profile_answers.insert(
                device.info.serial.clone(),
                ProfileAnswer::Shown(device.settings.clone(), device.names.clone()),
            );
        }
        seen.notice.clone_from(&notice);
        self.state.touch(now);
        if notice.is_none() {
            self.keep_last();
        }
        vec![Event::DeviceChanged { notice }]
    }

    fn pump_outputs(&self, device: &Device) -> Vec<Fan> {
        let marks = self.config.pump_marks.get(&device.info.serial);
        Fan::all()
            .filter(|fan| {
                let mark = marks.and_then(|marks| marks.get(&(fan.number() as u8)).copied());
                coldplate_ipc::is_pump(mark, &device.names.get(NameSlot::Fan(*fan)))
            })
            .collect()
    }

    pub(super) fn pump_tops(&self, device: &Device, next: &Settings) -> Vec<PumpFloor> {
        let held = self.overrides_at_work(device);
        self.pump_outputs(device)
            .into_iter()
            .filter_map(|fan| guard::top_lowered(next, &device.settings, fan, &held))
            .collect()
    }

    fn pumps_below(&self, device: &Device, stored: &Settings) -> Vec<PumpFloor> {
        let marks = self.config.pump_marks.get(&device.info.serial);
        guard::pump_floors(&device.settings, stored, &device.names, &|fan| {
            marks.and_then(|marks| marks.get(&fan).copied())
        })
    }

    fn notice_now(
        &self,
        device: &Device,
        notice: &ChangedNotice,
        stored: &Settings,
    ) -> ChangedNotice {
        ChangedNotice {
            differences: stored.differences(&device.settings).len().max(1) as u32,
            pumps: self.pumps_below(device, stored),
            lowers: self.pumps_slowed(device, stored),
            tops: self.pump_tops(device, stored),
            ..notice.clone()
        }
    }

    pub(super) fn refresh_question(&mut self) -> Vec<Event> {
        let (Some(device), Some(old)) = (&self.device, self.changed_notice()) else {
            return Vec::new();
        };
        let Ok(stored) = self.wanted_back(device, old) else {
            return Vec::new();
        };
        let notice = self.notice_now(device, old, &stored);
        if notice == *old || !self.answer_matches(device) {
            return Vec::new();
        }
        let serial = device.info.serial.clone();
        if let Some(seen) = self.state.stored.devices.get_mut(&serial) {
            seen.notice = Some(notice.clone());
        }
        self.state.touch(Instant::now());
        vec![Event::DeviceChanged {
            notice: Some(notice),
        }]
    }

    pub(super) fn show_question_again(&mut self, now: Instant) -> Vec<Event> {
        let (Some(device), Some(notice)) = (&self.device, self.unresolved_profile()) else {
            return Vec::new();
        };
        let serial = device.info.serial.clone();
        if self.answer_matches(device)
            || device.save_held
            || device.save_at.is_some()
            || self.parked_saves.contains_key(&serial)
        {
            return Vec::new();
        }
        let Ok(stored) = self.wanted_back(device, notice) else {
            return Vec::new();
        };
        if stored == device.settings {
            return self.set_changed_notice(None, now);
        }
        let notice = self.notice_now(device, notice, &stored);
        let answer = ProfileAnswer::Shown(device.settings.clone(), device.names.clone());
        self.profile_answers.insert(serial.clone(), answer);
        if let Some(seen) = self.state.stored.devices.get_mut(&serial) {
            seen.notice = Some(notice.clone());
        }
        self.state.touch(now);
        vec![Event::DeviceChanged {
            notice: Some(notice),
        }]
    }

    pub(super) fn pumps_put_back(&self, device: &Device, next: &Settings) -> Vec<String> {
        let own = |settings: &Settings, fan| {
            let root = guard::leader(settings, fan).map(|(root, _)| root);
            let values = |fan| {
                fan_settings(fan)
                    .map(|one| settings.get(one))
                    .collect::<Vec<_>>()
            };
            (settings.get(Setting::Mode(fan)), root, root.map(values))
        };
        self.pump_outputs(device)
            .into_iter()
            .filter(|fan| own(&device.settings, *fan) != own(next, *fan))
            .map(|fan| {
                // i18n: a line of the event log; {0} is the name of a pump output, {1} and {2} are powers such as "30 %" or "20 to 95 %"
                trf(
                    "Putting the settings back changed {0}: it can now run at {2}, before at {1}.",
                    &[
                        &in_quotes(&device.names.get(NameSlot::Fan(fan))),
                        &guard::power_span(&device.settings, fan),
                        &guard::power_span(next, fan),
                    ],
                )
            })
            .collect()
    }

    pub(super) fn compare_with_last(
        &mut self,
        seen: guard::Seen,
        before: Option<u16>,
        status: &Status,
        port: &mut dyn Port,
        now: Instant,
    ) -> Vec<Event> {
        let restarted = seen.restarted;
        let Some(device) = &self.device else {
            return Vec::new();
        };
        let active = device.settings.get(Setting::ActiveProfile);
        let kept = device.last.settings().cloned();
        let last = kept.is_some();
        let stored = kept.or_else(|| {
            let profile = u8::try_from(active)
                .ok()
                .filter(|profile| (1..=PROFILE_COUNT).contains(profile))?;
            let report = device.profiles.load(profile).ok().flatten()?;
            Some(Self::as_profile(
                &Settings::from_report(&report).ok()?,
                profile,
            ))
        });
        let Some(stored) = stored else {
            // i18n: a line of the event log; {0} is the number the device gives as its active profile
            self.events.note(&trf(
                "The OCTO has settings Coldplate did not write, with profile {0}, which Coldplate does \
                 not keep.",
                &[&active],
            ));
            return Vec::new();
        };
        let profile = u8::try_from(stored.get(Setting::ActiveProfile)).unwrap_or_default();
        if stored == device.settings {
            let line = if last {
                // i18n: a line of the event log after the device restarted or its settings were read again
                tr("The OCTO still has the settings Coldplate knows.")
            } else {
                // i18n: a line of the event log; {0} is the number of a device profile
                trf(
                    "The OCTO has settings Coldplate did not write; they are those of profile {0}.",
                    &[&profile],
                )
            };
            self.events.note(&line);
            let events = self.set_changed_notice(None, now);
            self.keep_last();
            return events;
        }
        let known = last || before == Some(stored.checksum());
        let lowers = self.pumps_slowed(device, &stored);
        let parts = |fan| {
            fan_settings(fan)
                .chain(TemperatureSensor::all().map(Setting::TemperatureOffset))
                .collect()
        };
        let held = self.overrides_at_work(device);
        let overrides = |fan: Fan| {
            held.iter().any(|held| held[fan.index()] != Override::NONE)
                || self
                    .config
                    .play
                    .overrides
                    .get(fan.index())
                    .is_some_and(|own| !own.is_none())
        };
        let tops = self.pump_tops(device, &stored);
        let pumps = self.pumps_below(device, &stored);
        let slower = !lowers.is_empty()
            || !last
                && self.pump_outputs(device).into_iter().any(|fan| {
                    !guard::never_slower(&device.settings, &stored, fan, &parts, &overrides)
                });
        let pump_lines = self.pumps_put_back(device, &stored);
        let serial = device.info.serial.clone();
        match profiles::keep_found(&self.folders.found, &serial, device.settings.as_report()) {
            Ok(None) => {}
            // i18n: a line of the event log; {0} is a file
            Ok(Some(path)) => self.events.note(&trf(
                "Kept a copy of the OCTO's settings as found in {0}.",
                &[&path.display()],
            )),
            // i18n: a line of the event log; {0} says what went wrong
            Err(error) => self.events.note(&trf(
                "Cannot keep a copy of the OCTO's settings: {0}",
                &[&error],
            )),
        }
        let notice = ChangedNotice {
            restarted,
            profile,
            differences: (stored.differences(&device.settings).len().max(1)) as u32,
            pumps,
            firmware: seen.firmware_changed,
            last,
            lowers,
            tops,
        };
        let waiting = self.unresolved_profile().is_some();
        let names = device.names.clone();
        let name = |fan: u8| {
            Fan::from_number(usize::from(fan))
                .map(|fan| names.get(NameSlot::Fan(fan)))
                .unwrap_or_default()
        };
        let told_already = device
            .told
            .as_ref()
            .is_some_and(|told| notice.pumps.iter().all(|pump| told.contains(pump)));
        if !restarted
            && told_already
            && (waiting || self.config.service.restart == RestartChoice::Nothing)
        {
            return if waiting {
                self.set_changed_notice(Some(notice), now)
            } else {
                Vec::new()
            };
        }
        let mut said = notice.text(&name);
        if let Some(device) = self.device.as_mut() {
            device.told = Some(notice.pumps.clone());
        }
        if let Some(programs) = self.other_writers(port) {
            said = format!("{said} {programs}");
        }
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &said);
        let too_often = self.put_back_too_often(now);
        match self.config.service.restart {
            RestartChoice::Nothing => Vec::new(),
            RestartChoice::PutBack if too_often => {
                // i18n: a line of the event log
                self.events.note(&tr(
                    "The OCTO was given other settings again and again; Coldplate asks instead of putting the profile back.",
                ));
                self.ask_about(notice, &said, now)
            }
            RestartChoice::PutBack if waiting => self.ask_about(notice, &said, now),
            RestartChoice::PutBack if slower => {
                // i18n: a line of the event log
                self.events.note(&tr(
                    "Putting the OCTO's settings back could slow a pump, so Coldplate asks first.",
                ));
                self.ask_about(notice, &said, now)
            }
            RestartChoice::PutBack if !known => {
                // i18n: a line of the event log; {0} is the number of a device profile
                self.events.note(&trf(
                    "Coldplate cannot tell whether profile {0} holds the last settings of the OCTO, so it asks first.",
                    &[&profile],
                ));
                self.ask_about(notice, &said, now)
            }
            RestartChoice::PutBack => {
                let mut back = self.alarms_back(port);
                if self.alarms_pending() {
                    back.extend(self.ask_about(notice, &said, now));
                    return back;
                }
                if let Err(message) = self.check_recovery_sources(&stored) {
                    self.events.note(&message);
                    back.extend(self.ask_about(notice, &said, now));
                    return back;
                }
                self.put_backs.push_back(now);
                let result = self.put_profile_back(profile, stored, status, port, now);
                let line = match result {
                    Err(events) => {
                        back.extend(events);
                        back.extend(self.ask_about(notice, &said, now));
                        if last {
                            // i18n: a line of the event log and a notification
                            tr("The settings from before could not be put back on the OCTO.")
                        } else {
                            // i18n: a line of the event log and a notification; {0} is the number of a device profile
                            trf(
                                "Profile {0} could not be put back on the OCTO.",
                                &[&profile],
                            )
                        }
                    }
                    Ok(events) => {
                        back.extend(events);
                        for pump in &pump_lines {
                            self.events
                                .note_as(coldplate_ipc::Category::Warning.name(), pump);
                        }
                        if last {
                            // i18n: a line of the event log and a notification
                            tr("The settings from before were put back on the OCTO.")
                        } else {
                            // i18n: a line of the event log and a notification; {0} is the number of a device profile
                            trf("Profile {0} was put back on the OCTO.", &[&profile])
                        }
                    }
                };
                self.events.note(&line);
                self.doer.notify(&Note {
                    source: "device-settings",
                    title: &tr("The OCTO had other settings"),
                    text: &format!("{said} {line}"),
                    category: coldplate_ipc::Category::Warning,
                    marked: false,
                    shown: Shown::For(30),
                });
                back
            }
            RestartChoice::Ask => self.ask_about(notice, &said, now),
        }
    }

    pub(super) fn other_writers(&mut self, port: &mut dyn Port) -> Option<String> {
        let mut programs = crate::host::fan_programs(&self.doer.processes());
        programs.extend(port.holders());
        programs.sort();
        programs.dedup();
        (!programs.is_empty()).then(|| {
            // i18n: added to what the event log and a notification say when the device has settings
            // i18n: Coldplate did not write; {0} is a list of program names, such as "fan2go, liquidctl"
            trf(
                "Programs running now that can change them: {0}.",
                &[&programs.join(", ")],
            )
        })
    }

    fn put_back_too_often(&mut self, now: Instant) -> bool {
        while self
            .put_backs
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) > PUT_BACK_SPAN)
        {
            self.put_backs.pop_front();
        }
        self.put_backs.len() >= PUT_BACK_LIMIT
    }

    fn ask_about(&mut self, notice: ChangedNotice, said: &str, now: Instant) -> Vec<Event> {
        if self.unresolved_profile().is_some() {
            return self.set_changed_notice(Some(notice), now);
        }
        let text = if notice.last {
            // i18n: a notification; {0} is whole sentences on how the device's settings differ from before
            trf(
                "{0} Open Coldplate to put the settings from before back or keep the new ones.",
                &[&said],
            )
        } else {
            // i18n: a notification; {0} is whole sentences on how the device's settings differ from its profile, {1} the profile's number
            trf(
                "{0} Open Coldplate to put profile {1} back or keep them.",
                &[&said, &notice.profile],
            )
        };
        self.doer.notify(&Note {
            source: "device-settings",
            title: &tr("The OCTO had other settings"),
            text: &text,
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
        self.set_changed_notice(Some(notice), now)
    }

    fn put_profile_back(
        &mut self,
        profile: u8,
        stored: Settings,
        status: &Status,
        port: &mut dyn Port,
        now: Instant,
    ) -> Result<Vec<Event>, Vec<Event>> {
        self.raise_before_write(&stored, port);
        let Some(device) = self.device.as_mut() else {
            return Err(Vec::new());
        };
        let risks = alarms_raised_at_once(&device.settings, &stored, Some(status));
        let passed = device.lift_change_hold(&mut self.held_saves);
        match Self::write_settings(device, port, stored, Keeping::Tried(&self.events)) {
            Ok(mut events) => {
                device.owe_save(now);
                if let Some(wrote) = passed {
                    events = self.passed_change_hold(wrote, events);
                }
                self.warn_profile_alarms(profile, &risks);
                self.keep_last();
                events.extend(self.set_changed_notice(None, now));
                Ok(events)
            }
            Err(error) => {
                let mut events = Vec::new();
                let message = error.recover(self, port, passed, &mut events);
                if events
                    .iter()
                    .all(|event| matches!(event, Event::OctoSaveHeld { .. }))
                {
                    self.events
                        // i18n: a line of the event log; {0} says what went wrong
                        .note(&trf("Cannot write to the OCTO: {0}", &[&message]));
                }
                Err(events)
            }
        }
    }

    pub(super) fn matches_profile(device: &Device) -> bool {
        let active = device.settings.get(Setting::ActiveProfile);
        u8::try_from(active)
            .ok()
            .and_then(|profile| device.profiles.load(profile).ok().flatten())
            .and_then(|report| Settings::from_report(&report).ok())
            .is_some_and(|mut stored| {
                stored.set(Setting::ActiveProfile, active).is_ok() && stored == device.settings
            })
    }

    pub(super) fn profiles_event(device: &Device) -> Event {
        let saved = (1..=PROFILE_COUNT)
            .map(|profile| device.profiles.saved_at(profile))
            .collect();
        Event::Profiles {
            saved,
            device_matches_active: Self::matches_profile(device),
            names: (1..=PROFILE_COUNT)
                .map(|profile| device.profiles.name(profile))
                .collect(),
            replaced: device.last.replaced(&device.settings).map(|replaced| {
                coldplate_ipc::ReplacedSettings {
                    profile: replaced.settings.get(Setting::ActiveProfile) as u8,
                    report: coldplate_ipc::hex::encode(replaced.settings.as_report()),
                }
            }),
        }
    }

    pub(super) fn copy_fan(&mut self, fan: u8, confirmed: bool) -> Outcome {
        let Some(device) = self.device.as_ref() else {
            return Outcome::failed(tr("No device is connected."));
        };
        let Some(copied) = Fan::from_number(usize::from(fan)) else {
            // i18n: {0} is a number
            return Outcome::failed(trf("There is no fan output {0}.", &[&fan]));
        };
        let active = device.settings.get(Setting::ActiveProfile);
        let marks = self.config.pump_marks.get(&device.info.serial);
        let (mut profiles, mut skipped, mut lowered, mut copies) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for profile in 1..=PROFILE_COUNT {
            if i32::from(profile) == active {
                continue;
            }
            let before = match device.profiles.load(profile) {
                Ok(Some(report)) => match Settings::from_report(&report) {
                    Ok(before) => before,
                    Err(error) => {
                        return Outcome::failed(trf(
                            "The stored profile is damaged: {0}",
                            &[&error],
                        ));
                    }
                },
                Ok(None) => {
                    skipped.push(profile);
                    continue;
                }
                Err(error) => {
                    return Outcome::failed(trf("Cannot read the profile: {0}", &[&error]));
                }
            };
            let mut after = before.clone();
            for setting in fan_settings(copied) {
                if let Err(error) = after.set(setting, device.settings.get(setting)) {
                    return Outcome::failed(error.to_string());
                }
            }
            for each in Fan::all() {
                if let Some((lowest, kept)) = guard::lowered(&after, &before, each) {
                    let number = each.number() as u8;
                    let mark = marks.and_then(|marks| marks.get(&number)).copied();
                    lowered.push(coldplate_ipc::CopyFloor {
                        profile,
                        fan: number,
                        lowest,
                        kept,
                        pump: coldplate_ipc::is_pump(mark, &device.names.get(NameSlot::Fan(each))),
                    });
                }
            }
            profiles.push(profile);
            copies.push((profile, after));
        }
        if profiles.is_empty() {
            // i18n: an answer to a request to copy a fan's settings into the other device profiles
            return Outcome::failed(tr("No other device profile is stored to copy into."));
        }
        lowered.sort_by_key(|row| (!row.pump, row.profile, row.fan));
        let copy = |stored: bool| Event::FanCopy {
            fan,
            profiles: profiles.clone(),
            lowered: lowered.clone(),
            skipped: skipped.clone(),
            stored,
        };
        if !confirmed {
            return Outcome {
                broadcast: Vec::new(),
                reply: vec![copy(false), Event::Done],
            };
        }
        for (_, after) in &copies {
            if let Err(message) = self.remote_settings(Some(after), None) {
                return Outcome::failed(message);
            }
        }
        for (profile, after) in &copies {
            if let Err(error) = device.profiles.save(*profile, after.as_report()) {
                return Outcome::failed(trf("Cannot save the profile: {0}", &[&error]));
            }
        }
        let listed: Vec<String> = profiles.iter().map(ToString::to_string).collect();
        // i18n: a line of the event log; {0} is the name of a fan output, {1} numbers of device profiles such as "2, 3, 4"
        let line = trf(
            "The settings of {0} were copied into device profiles {1}.",
            &[
                &in_quotes(&device.names.get(NameSlot::Fan(copied))),
                &listed.join(", "),
            ],
        );
        let profiles_event = Self::profiles_event(device);
        let reply = vec![copy(true), Event::Done];
        self.events.note(&line);
        Outcome {
            broadcast: vec![profiles_event],
            reply,
        }
    }
}
