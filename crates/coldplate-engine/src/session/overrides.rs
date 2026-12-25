use coldplate_ipc::i18n::{tr, tr_static, trf};
use coldplate_ipc::play::{Action, AutoRule, OutputAction, RuleCondition};
use coldplate_ipc::pumps::{
    PoweradjustLink, UnprovenOutput, affected_pump, could_lower, poweradjust_links,
    reads_set_power, remove_links, triggered_by_set_power,
};
use coldplate_ipc::quadro::Feed;
use coldplate_ipc::values::{self, Source};
use coldplate_ipc::{Event, FanOverride, InputControl, InputValue, Unit};
use coldplate_proto::octo::{
    FIRST_STRIP_CHANNEL, Fan, NameSlot, Names, OVERRIDE_CHANNELS, Override, STRIP_COUNT, Settings,
    Status,
};
use coldplate_proto::versions::OCTO_OVERRIDE_FROM;

use super::profiles::fan_settings;
use super::{Config, Device, Outcome, Port, Session};
use crate::fans;

#[derive(PartialEq)]
enum SetPowerUse<'a> {
    Action(&'a OutputAction),
    Rule(&'a AutoRule),
    Feed(&'a str, &'a Feed),
    Source(usize, &'a str),
}

fn set_power_uses(config: &Config) -> Vec<SetPowerUse<'_>> {
    let (feeds, sensors) = (&config.software_sensors, &config.play.sensors);
    let reads = |id: &str| reads_set_power(id, feeds, sensors);
    let actions = config.play.actions.iter().filter(|action| {
        matches!(
            action.action,
            Action::SetInput { .. } | Action::SwitchProfile { .. }
        ) && triggered_by_set_power(&action.graph, feeds, sensors)
    });
    let rules = config.play.profiles.rules.iter().filter(|rule| {
        rule.conditions.iter().any(
            |condition| matches!(condition, RuleCondition::Compare { value, .. } if reads(value)),
        )
    });
    let quadro = config
        .quadro_feeds
        .iter()
        .map(|set| (&set.target.serial, &set.slots));
    let aquaero = config
        .aquaero_feeds
        .iter()
        .map(|set| (&set.serial, &set.slots));
    let slots = quadro.chain(aquaero).flat_map(|(serial, slots)| {
        slots
            .iter()
            .filter(|slot| reads(&format!("host/{}", slot.source)))
            .map(move |slot| SetPowerUse::Feed(serial, slot))
    });
    let sources = feeds.iter().enumerate().filter_map(|(slot, source)| {
        let source = source.as_deref()?;
        reads(&format!("host/{source}")).then_some(SetPowerUse::Source(slot, source))
    });
    actions
        .map(SetPowerUse::Action)
        .chain(rules.map(SetPowerUse::Rule))
        .chain(slots)
        .chain(sources)
        .collect()
}

impl Session {
    fn check_set_power(&self, config: &Config) -> Result<(), String> {
        let old = set_power_uses(&self.config);
        match set_power_uses(config).iter().find(|new| !old.contains(new)) {
            None => Ok(()),
            Some(SetPowerUse::Action(_)) => Err(tr(
                "“Set power” of an aquaero 4 is a stored setting, not a measured output, so it cannot trigger an output action that sets an input or loads a profile.",
            )),
            Some(SetPowerUse::Rule(_)) => Err(tr(
                "“Set power” of an aquaero 4 is a stored setting, not a measured output, so it cannot choose a global profile.",
            )),
            Some(SetPowerUse::Feed(..) | SetPowerUse::Source(..)) => Err(tr(
                "“Set power” of an aquaero 4 is a stored setting, not a measured output, so it cannot feed a software sensor.",
            )),
        }
    }

    pub(super) fn check_poweradjust(
        &self,
        config: &Config,
        settings: Option<&Settings>,
        names: Option<&Names>,
    ) -> Result<(), String> {
        self.check_set_power(config)?;
        let Some(device) = &self.device else {
            let controls = |c: &Config| {
                coldplate_ipc::pumps::poweradjust_controls(
                    None,
                    &c.play.overrides,
                    &c.software_sensors,
                    &c.play.sensors,
                )
            };
            let old = controls(&self.config);
            if let Some(link) = controls(config).iter().find(|link| !old.contains(link)) {
                return Err(match link.output {
                    UnprovenOutput::Poweradjust3 => tr(
                        "Reconnect the OCTO to check which outputs drive pumps before linking the unverified poweradjust 3 output reading.",
                    ),
                    UnprovenOutput::Aquaero4SetPower => tr(
                        "Reconnect the OCTO to check which outputs drive pumps before linking “Set power” of an aquaero 4.",
                    ),
                });
            }
            return Ok(());
        };
        let marks = self.pump_mark_list();
        let (now, named) = (&device.settings, names.unwrap_or(&device.names));
        let next = self.pump_links(config, settings.unwrap_or(now), named, &marks);
        if !next.is_empty() {
            let old = self.pump_links(&self.config, now, named, &marks);
            if let Some(link) = next.iter().find(|link| !old.contains(link)) {
                let pump = link.pump.number();
                return Err(match link.output {
                    // i18n: {0} is the output number of the affected pump
                    UnprovenOutput::Poweradjust3 => trf(
                        "The poweradjust 3 output reading is unverified. Choose another source for the pump on output {0} or the fan it follows.",
                        &[&pump],
                    ),
                    // i18n: {0} is the output number of the affected pump
                    UnprovenOutput::Aquaero4SetPower => trf(
                        "“Set power” of an aquaero 4 is a stored setting, not a measured output. Choose another source for the pump on output {0} or the fan it follows.",
                        &[&pump],
                    ),
                });
            }
        }
        Ok(())
    }

    pub(super) fn pump_links(
        &self,
        config: &Config,
        settings: &Settings,
        names: &Names,
        marks: &[Option<bool>],
    ) -> Vec<PoweradjustLink> {
        let (play, feeds) = (&config.play, &config.software_sensors);
        poweradjust_links(
            settings,
            names,
            marks,
            &play.overrides,
            feeds,
            &play.sensors,
        )
    }

    pub(super) fn check_pump_name(&self, device: &Device, names: &Names) -> Result<(), String> {
        let links = self.pump_links(
            &self.config,
            &device.settings,
            names,
            &self.pump_mark_list(),
        );
        let renamed = |link: &&PoweradjustLink| {
            let slot = NameSlot::Fan(link.pump);
            link.is_set_power() && names.get(slot) != device.names.get(slot)
        };
        links.iter().find(renamed).map_or(Ok(()), |link| {
            // i18n: {0} is the number of an output being renamed to a name with “pump” in it; “This output drives a pump” is a switch in the window
            Err(trf(
                "“Set power” of an aquaero 4 is a stored setting, not a measured output, and must not drive a pump. Open Fans → output {0} and switch on “This output drives a pump” first. That removes the link. Then change the name.",
                &[&link.pump.number()],
            ))
        })
    }

    pub(super) fn note_unlinked(
        &self,
        links: &[PoweradjustLink],
        problem: Option<String>,
    ) -> String {
        let line = |link: &PoweradjustLink| {
            // i18n: a line of the event log and a notification; {0} is the number of a fan output, {1} the number of the output that drives a pump, sometimes the same
            trf(
                "“Set power” of an aquaero 4 no longer changes output {0}, because the pump on output {1} depends on it. The speed may change. Check that the pump runs.",
                &[&link.fan.number(), &link.pump.number()],
            )
        };
        let mut lines: Vec<String> = links.iter().map(line).collect();
        lines.dedup();
        lines.extend(problem);
        let text = lines.join("\n");
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &text);
        text
    }

    pub(super) fn drop_set_power_links(&mut self) -> Vec<Event> {
        let awaiting = self.awaiting_octo_reports();
        let Some(device) = self.device.as_ref().filter(|_| !awaiting) else {
            return Vec::new();
        };
        let marks = self.pump_mark_list();
        let mut links = self.pump_links(&self.config, &device.settings, &device.names, &marks);
        links.retain(PoweradjustLink::is_set_power);
        if links.is_empty() {
            return Vec::new();
        }
        let mut changed = self.config.clone();
        remove_links(&mut changed.play.overrides, &links);
        let problem = self.commit(changed).err();
        remove_links(&mut self.config.play.overrides, &links);
        let text = self.note_unlinked(&links, problem);
        self.warn_pump_protection("set-power", &text);
        vec![self.overrides_event()]
    }

    pub(super) fn read_last(&self, id: &str) -> Option<f64> {
        let mut inputs = self.config.play.inputs.iter().zip(&self.input_values);
        let input = inputs.find(|(input, _)| id == format!("host/{}", input.host_id()));
        if let Some((input, value)) = input {
            return input.active.then_some(*value);
        }
        let (status, host) = &self.reading;
        Source::parse(id, &self.host_sensors, &self.config.software_sensors)
            .and_then(|source| source.read(status.as_ref(), host))
    }

    pub(super) fn own_overrides(
        &self,
        read: &dyn Fn(&str) -> Option<f64>,
    ) -> [Override; OVERRIDE_CHANNELS] {
        let unit = |id: &str| {
            Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                .and_then(|source| source.unit(&self.host_sensors, &self.config.software_sensors))
        };
        let mut overrides = [Override::NONE; OVERRIDE_CHANNELS];
        for (fan, wanted) in overrides.iter_mut().zip(&self.config.play.overrides) {
            let (input, output, scale) = wanted.now(read, &unit);
            let fitted = |value: f64, low: f64, high: f64| {
                if value.is_finite() {
                    value.round().clamp(low, high) as i16
                } else {
                    0
                }
            };
            let offset = |value: f64| {
                fitted(
                    value * 100.0,
                    -Override::OFFSET_LIMIT * 100.0,
                    Override::OFFSET_LIMIT * 100.0,
                )
            };
            *fan = Override {
                input_offset: offset(input),
                output_offset: offset(output),
                output_scale: if scale.is_finite() {
                    fitted(scale * 1000.0, 0.0, Override::SCALE_LIMIT * 1000.0)
                } else {
                    Override::NONE.output_scale
                },
            };
        }
        for strip in &mut overrides[FIRST_STRIP_CHANNEL..] {
            *strip = Override {
                output_scale: strip.output_scale,
                ..Override::NONE
            };
        }
        overrides
    }

    pub(super) fn overrides_now(
        &self,
        status: Option<&Status>,
        read: &dyn Fn(&str) -> Option<f64>,
    ) -> [Override; OVERRIDE_CHANNELS] {
        match &self.device {
            Some(device) => self.overrides_with(&device.settings, status, read),
            None => self.own_overrides(read),
        }
    }

    fn overrides_with(
        &self,
        settings: &Settings,
        status: Option<&Status>,
        read: &dyn Fn(&str) -> Option<f64>,
    ) -> [Override; OVERRIDE_CHANNELS] {
        let mut overrides = self.own_overrides(read);
        let Some(device) = self.trimmed_device() else {
            return overrides;
        };
        let wanted = Override::typed_offset(self.trim()).unwrap_or_default();
        let most = (Override::OFFSET_LIMIT * 100.0) as i16;
        let marks = self.pump_mark_list();
        for fan in fans::trimmed(settings, &device.names, &marks, &self.held_apart()) {
            let own = &mut overrides[fan.index()];
            let added = if wanted <= 0 {
                let status = status.filter(|_| !self.web.rewritten[fan.index()]);
                fans::quieter(settings, status, fan, *own, wanted)
            } else {
                wanted
            };
            own.output_offset = (own.output_offset + added).clamp(-most, most);
        }
        overrides
    }

    pub(super) fn raise_before_write(&mut self, next: &Settings, port: &mut dyn Port) {
        let shown = self.reading.0.as_ref().map(Status::overrides);
        let (Some(device), Some(held)) = (self.trimmed_device(), self.overrides_unseen.or(shown))
        else {
            return;
        };
        let now = &device.settings;
        let changed = |fan| fan_settings(fan).any(|one| now.get(one) != next.get(one));
        let rewritten = Fan::all().map(changed).collect::<Vec<_>>();
        if !rewritten.contains(&true) {
            return;
        }
        for (fan, changed) in self.web.rewritten.iter_mut().zip(rewritten) {
            *fan |= changed;
        }
        let status = self.reading.0.as_ref();
        let wanted = self.overrides_with(next, status, &|id| self.read_last(id));
        let mut raised = held;
        for (fan, wanted) in raised[..FIRST_STRIP_CHANNEL].iter_mut().zip(wanted) {
            fan.output_offset = fan.output_offset.max(wanted.output_offset);
        }
        if raised == held {
            return;
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "the offset of the web page lets go of a fan before its new settings could stop it"
        )]
        match port.send_overrides(&raised) {
            Ok(()) => self.overrides_unseen = Some(raised),
            Err(error) => eprintln!("could not raise the offset of the web page: {error}"),
        }
    }

    pub(super) fn let_go_at_stop(&mut self, port: &mut dyn Port) {
        self.let_go_of_sound(port);
        self.let_go_of_overrides(port);
    }

    fn let_go_of_overrides(&mut self, port: &mut dyn Port) {
        let known = self
            .device
            .as_ref()
            .is_some_and(|device| device.info.firmware >= OCTO_OVERRIDE_FROM);
        let shown = self.reading.0.as_ref().map(Status::overrides);
        let Some(held) = self.overrides_unseen.or(shown) else {
            return;
        };
        if !known || self.listening.firmware.pending() {
            return;
        }
        let kept = if self.trim() == 0.0 {
            held
        } else {
            self.end_trim();
            self.own_overrides(&|id| self.read_last(id))
        };
        let mut released = kept;
        for (fan, link) in released[..FIRST_STRIP_CHANNEL]
            .iter_mut()
            .zip(&self.config.play.overrides)
            .filter(|(_, link)| link.linked)
        {
            if !link.output_source.is_empty() {
                fan.output_offset = fan.output_offset.max(Override::NONE.output_offset);
            }
            if !link.scale_source.is_empty() {
                fan.output_scale = fan.output_scale.max(Override::NONE.output_scale);
            }
        }
        if released == held {
            return;
        }
        let outputs: Vec<String> = (1..)
            .zip(released.iter().zip(&kept))
            .filter(|(_, (released, kept))| released != kept)
            .map(|(number, _): (usize, _)| number.to_string())
            .collect();
        #[expect(
            clippy::disallowed_methods,
            reason = "the offset of the web page ends at a stop, and linked parts that lowered a fan go back to neutral, because nothing updates them any more"
        )]
        let sent = port.send_overrides(&released);
        match sent {
            Ok(()) if outputs.is_empty() => {}
            // i18n: a line of the event log; {0} lists output numbers such as "2, 5"
            Ok(()) => self.events.note(&trf(
                "Sent a release of linked overrides that lowered outputs: {0}",
                &[&outputs.join(", ")],
            )),
            Err(error) if outputs.is_empty() => {
                eprintln!("could not end the offset of the web page: {error}");
            }
            Err(error) => self.events.note_as(
                coldplate_ipc::Category::Warning.name(),
                // i18n: a line of the event log; {0} lists output numbers such as "2, 5", {1} says what went wrong
                &trf(
                    "Linked overrides may still lower outputs {0}. Releasing them failed: {1}",
                    &[&outputs.join(", "), &error],
                ),
            ),
        }
    }

    pub(super) fn overrides_event(&self) -> Event {
        let mut overrides = self.config.play.overrides.clone();
        overrides.resize(OVERRIDE_CHANNELS, FanOverride::default());
        Event::Overrides {
            overrides,
            trim: self.trim(),
            back: self.held_back(),
            apart: self.held_apart(),
        }
    }

    pub(super) fn overrides_refused(&self) -> Option<Outcome> {
        let firmware = self.device.as_ref()?.info.firmware;
        (firmware < OCTO_OVERRIDE_FROM).then(|| {
            // i18n: {0} is the firmware version the OCTO reports, {1} a version number such as 1017
            Outcome::failed(trf(
                "This OCTO reports firmware {0}. Coldplate sends override packets only from firmware {1} on.",
                &[&firmware, &OCTO_OVERRIDE_FROM],
            ))
        })
    }

    fn unconfirmed(&self, fan: Fan, next: &FanOverride, confirmed: bool) -> Option<Outcome> {
        if self.device.is_none() {
            let now = self.config.play.overrides.get(fan.index()).cloned();
            return could_lower(&now.unwrap_or_default(), next)
                .then(|| Outcome::failed(tr("No OCTO is connected.")));
        }
        let pump = self.slowed_by_override(fan, next).filter(|_| !confirmed)?;
        Some(Self::needs_confirmation(&affected_pump(pump)))
    }

    pub(super) fn needs_confirmation(question: &str) -> Outcome {
        Outcome::failed(format!(
            "{question} {}",
            tr(
                "This change needs confirmation for a pump or the signal output. Update and restart the window or coldplatectl, then review the change again."
            )
        ))
    }

    pub(super) fn set_override(
        &mut self,
        fan: u8,
        settings: FanOverride,
        confirmed: bool,
    ) -> Outcome {
        let Some(fan) = Fan::from_number(usize::from(fan)) else {
            return Outcome::failed(trf("There is no fan {0}.", &[&fan]));
        };
        if !settings.is_none()
            && let Some(refused) = self.overrides_refused()
        {
            return refused;
        }
        let numbers_ok = Override::typed_offset(settings.input_offset).is_some()
            && Override::typed_offset(settings.output_offset).is_some()
            && Override::typed_scale(settings.output_scale).is_some();
        if !numbers_ok || !Self::override_ids_ok(&settings) {
            return Outcome::failed(tr(
                "An input offset is up to 100 K either way, an output offset up to 100 % either \
                 way, and an output scale between 0 and 10.",
            ));
        }
        if let Some(refused) = self.unconfirmed(fan, &settings, confirmed) {
            return refused;
        }
        self.put_override(fan.index(), settings)
    }

    fn override_ids_ok(settings: &FanOverride) -> bool {
        [
            &settings.input_source,
            &settings.output_source,
            &settings.scale_source,
        ]
        .iter()
        .all(|id| id.len() <= 200)
    }

    pub(super) fn set_strip_override(&mut self, strip: u8, settings: FanOverride) -> Outcome {
        let number = usize::from(strip);
        if !(1..=STRIP_COUNT).contains(&number) {
            return Outcome::failed(trf("There is no strip {0}.", &[&strip]));
        }
        if Override::typed_scale(settings.output_scale).is_none()
            || !Self::override_ids_ok(&settings)
        {
            return Outcome::failed(tr("An output scale is between 0 and 10."));
        }
        if !settings.is_none()
            && let Some(refused) = self.overrides_refused()
        {
            return refused;
        }
        let settings = FanOverride {
            input_offset: 0.0,
            output_offset: 0.0,
            input_source: String::new(),
            output_source: String::new(),
            ..settings
        };
        self.put_override(FIRST_STRIP_CHANNEL + number - 1, settings)
    }

    fn put_override(&mut self, channel: usize, settings: FanOverride) -> Outcome {
        if settings.linked
            && [
                &settings.input_source,
                &settings.output_source,
                &settings.scale_source,
            ]
            .iter()
            .any(|id| !values::can_drive_override(id))
        {
            return Outcome::failed(tr(
                "A raw output or torque reading cannot drive an override.",
            ));
        }
        let mut changed = self.config.clone();
        let length = changed
            .play
            .overrides
            .len()
            .max(channel + 1)
            .max(Fan::COUNT);
        changed
            .play
            .overrides
            .resize(length, FanOverride::default());
        changed.play.overrides[channel] = settings;
        if changed.play.overrides.iter().all(FanOverride::is_none)
            && changed.play.overrides.iter().all(|one| !one.linked)
        {
            changed.play.overrides.clear();
        }
        match self.commit(changed) {
            Ok(_) => Outcome::done(vec![self.overrides_event()]),
            Err(message) => Outcome::failed(message),
        }
    }

    pub(super) fn link_override(&mut self, fan: u8, parts: [bool; 3], confirmed: bool) -> Outcome {
        let Some(fan) = Fan::from_number(usize::from(fan)) else {
            return Outcome::failed(trf("There is no fan {0}.", &[&fan]));
        };
        if parts.contains(&true)
            && let Some(refused) = self.overrides_refused()
        {
            return refused;
        }
        let number = fan.number() as u8;
        let overrides = &self.config.play.overrides;
        let current = overrides.get(fan.index()).cloned().unwrap_or_default();
        let linked = current.linked_to_inputs(number, parts);
        if let Some(refused) = self.unconfirmed(fan, &linked, confirmed) {
            return refused;
        }
        let fan_name = self
            .device
            .as_ref()
            .map(|device| device.names.get(NameSlot::Fan(fan)))
            .filter(|name| !name.trim().is_empty())
            // i18n: what a fan output is called while it has no name
            .unwrap_or_else(|| trf("Fan {0}", &[&fan.number()]));
        let kinds = [
            (tr_static("Input offset"), Unit::Number, 0, 100.0, 0.0),
            (tr_static("Output offset"), Unit::Percent, 0, 100.0, 0.0),
            (tr_static("Output scale"), Unit::Number, 2, 2.0, 1.0),
        ];
        let mut inputs = self.config.play.inputs.clone();
        for (part, (title, unit, decimals, maximum, startup)) in kinds.into_iter().enumerate() {
            if !parts[part] {
                continue;
            }
            let id = FanOverride::input_id(number, part);
            if !inputs.iter().any(|input| input.id == id) {
                inputs.push(InputValue {
                    id,
                    name: format!("OCTO.{fan_name}.{title}"),
                    active: true,
                    unit,
                    decimals,
                    minimum: 0.0,
                    maximum,
                    startup,
                    restore: false,
                    controls: vec![InputControl {
                        tray: true,
                        ..InputControl::slider()
                    }],
                    icon: String::new(),
                });
            }
        }
        let made = self.set_inputs(inputs);
        if made.reply != [Event::Done] {
            return made;
        }
        let mut outcome = self.set_override(number, linked, confirmed);
        let mut broadcast = made.broadcast;
        broadcast.append(&mut outcome.broadcast);
        outcome.broadcast = broadcast;
        outcome
    }

    pub(super) fn link_strip_override(&mut self, strip: u8) -> Outcome {
        let number = usize::from(strip);
        if !(1..=STRIP_COUNT).contains(&number) {
            return Outcome::failed(trf("There is no strip {0}.", &[&strip]));
        }
        if let Some(refused) = self.overrides_refused() {
            return refused;
        }
        let id = format!("strip{number}-output-scale");
        let mut inputs = self.config.play.inputs.clone();
        if !inputs.iter().any(|input| input.id == id) {
            // i18n: one of the two LED strips of a device; {0} is 1 or 2
            let strip_name = trf("Strip {0}", &[&number]);
            inputs.push(InputValue {
                id: id.clone(),
                name: format!("OCTO.{strip_name}.{}", tr("Output scale")),
                active: true,
                unit: Unit::Number,
                decimals: 2,
                minimum: 0.0,
                maximum: 2.0,
                startup: 1.0,
                restore: false,
                controls: vec![InputControl {
                    tray: true,
                    ..InputControl::slider()
                }],
                icon: "sun".to_string(),
            });
        }
        let made = self.set_inputs(inputs);
        if made.reply != [Event::Done] {
            return made;
        }
        let channel = FIRST_STRIP_CHANNEL + number - 1;
        let mut current = self
            .config
            .play
            .overrides
            .get(channel)
            .cloned()
            .unwrap_or_default();
        current.linked = true;
        current.scale_source = format!("host/input/{id}");
        let mut outcome = self.set_strip_override(strip, current);
        let mut broadcast = made.broadcast;
        broadcast.append(&mut outcome.broadcast);
        outcome.broadcast = broadcast;
        outcome
    }
}
