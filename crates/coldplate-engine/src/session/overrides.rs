use coldplate_ipc::i18n::{tr, tr_static, trf};
use coldplate_ipc::play::{Action, AutoRule, OutputAction, RuleCondition};
use coldplate_ipc::pumps::{
    affected_pump, could_lower, follows_set_power, reads_set_power, triggered_by_set_power,
};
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
    Feed(&'a str, u8, &'a str),
    Source(usize, &'a str),
    Override(usize, &'a FanOverride),
    QuadroOverride(&'a str, usize, &'a FanOverride),
}

fn set_power_uses(config: &Config) -> Vec<SetPowerUse<'_>> {
    let (feeds, worked) = (&config.software_sensors, config.play.worked());
    let reads = |id: &str| reads_set_power(id, feeds, worked);
    let actions = config.play.actions.iter().filter(|action| {
        matches!(
            action.action,
            Action::SetInput { .. } | Action::SwitchProfile { .. }
        ) && triggered_by_set_power(&action.graph, feeds, worked)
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
    let wide = config.quadro_wide_feeds.iter().flat_map(|set| {
        let slots = set.slots.iter();
        slots.map(move |slot| (&set.target.serial, slot.sensor, &slot.source))
    });
    let slots = quadro
        .chain(aquaero)
        .flat_map(|(serial, slots)| slots.iter().map(move |s| (serial, s.sensor, &s.source)))
        .chain(wide)
        .filter(|(_, _, source)| reads(&format!("host/{source}")))
        .map(|(serial, sensor, source)| SetPowerUse::Feed(serial, sensor, source));
    let sources = feeds.iter().enumerate().filter_map(|(slot, source)| {
        let source = source.as_deref()?;
        reads(&format!("host/{source}")).then_some(SetPowerUse::Source(slot, source))
    });
    let overrides = config.play.overrides.iter().enumerate();
    let overrides = overrides
        .filter(|(_, over)| follows_set_power(over, feeds, worked))
        .map(|(channel, over)| SetPowerUse::Override(channel, over));
    let on_quadros = config.play.quadro_overrides.iter().flat_map(|unit| {
        let channels = unit.channels.iter().enumerate();
        channels
            .filter(|(_, over)| follows_set_power(over, feeds, worked))
            .map(|(channel, over)| SetPowerUse::QuadroOverride(&unit.serial, channel, over))
    });
    actions
        .map(SetPowerUse::Action)
        .chain(rules.map(SetPowerUse::Rule))
        .chain(slots)
        .chain(sources)
        .chain(overrides)
        .chain(on_quadros)
        .collect()
}

/// An input offset, an output offset and a scale as the numbers of a packet.
pub(super) fn as_sent((input, output, scale): (f64, f64, f64)) -> Override {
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
    Override {
        input_offset: offset(input),
        output_offset: offset(output),
        output_scale: if scale.is_finite() {
            fitted(scale * 1000.0, 0.0, Override::SCALE_LIMIT * 1000.0)
        } else {
            Override::NONE.output_scale
        },
    }
}

pub(super) fn drives_no_override(settings: &FanOverride) -> Option<Outcome> {
    let id = [
        &settings.input_source,
        &settings.output_source,
        &settings.scale_source,
    ]
    .into_iter()
    .find(|id| !values::can_drive_override(id))?;
    let automation = id
        .strip_prefix("host/")
        .is_some_and(values::of_an_automation);
    Some(Outcome::failed(if automation {
        // i18n: refused when an output action or a hotkey is chosen as a source of a fan's override
        tr("The reading of an output action or a hotkey cannot drive an override.")
    } else {
        tr("A raw output or torque reading cannot drive an override.")
    }))
}

/// The input value a part of an override is linked to: input offset, output offset or scale.
pub(super) fn override_input(id: String, output: &str, part: usize, icon: &str) -> InputValue {
    let (title, unit, decimals, maximum, startup) = [
        (tr_static("Input offset"), Unit::Number, 0, 100.0, 0.0),
        (tr_static("Output offset"), Unit::Percent, 0, 100.0, 0.0),
        (tr_static("Output scale"), Unit::Number, 2, 2.0, 1.0),
    ][part];
    let name = format!("{output}.{title}");
    InputValue {
        id,
        name: name.clone(),
        active: true,
        unit,
        decimals,
        minimum: 0.0,
        maximum,
        startup,
        restore: false,
        controls: vec![InputControl {
            name,
            icon: icon.to_string(),
            tray: true,
            ..InputControl::slider()
        }],
        icon: icon.to_string(),
    }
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
            Some(SetPowerUse::Override(..) | SetPowerUse::QuadroOverride(..)) => Err(tr(
                "“Set power” of an aquaero 4 is a stored setting, not a measured output, so it cannot change the speed of a fan or pump or the brightness of a strip.",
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
                    c.play.worked(),
                )
            };
            let old = controls(&self.config);
            if controls(config).iter().any(|link| !old.contains(link)) {
                return Err(tr(
                    "Reconnect the OCTO to check which outputs drive pumps before linking the unverified poweradjust 3 output reading.",
                ));
            }
            return Ok(());
        };
        let marks = self.pump_mark_list();
        let links = |config: &Config, settings: &Settings| {
            coldplate_ipc::pumps::poweradjust_links(
                settings,
                names.unwrap_or(&device.names),
                &marks,
                &config.play.overrides,
                &config.software_sensors,
                config.play.worked(),
            )
        };
        let next = links(config, settings.unwrap_or(&device.settings));
        if !next.is_empty() {
            let old = links(&self.config, &device.settings);
            if let Some(link) = next.iter().find(|link| !old.contains(link)) {
                // i18n: {0} is the output number of the affected pump
                return Err(trf(
                    "The poweradjust 3 output reading is unverified. Choose another source for the pump on output {0} or the fan it follows.",
                    &[&link.pump.number()],
                ));
            }
        }
        Ok(())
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
            *fan = as_sent(wanted.now(read, &unit));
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

    pub(super) fn overrides_at_work(&self, device: &Device) -> [[Override; OVERRIDE_CHANNELS]; 2] {
        let status = self.reading.0.as_ref();
        let held = self
            .overrides_unseen
            .or(status.map(Status::overrides))
            .unwrap_or_default();
        // A device that just started holds none until the next sample sends them again.
        let wanted = if device.info.firmware < OCTO_OVERRIDE_FROM {
            held
        } else {
            self.overrides_with(&device.settings, status, &|id| self.read_last(id))
        };
        [held, wanted]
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
        // An input offset below 0 speeds up a fan that runs on a falling curve.
        let faster = |fan: Fan| {
            let falls = self
                .device
                .as_ref()
                .is_some_and(|device| fans::on_falling_curve(&device.settings, fan));
            let status = self.reading.0.as_ref();
            falls && status.is_some_and(|now| now.fans[fan.index()].controller_centipercent > 0)
        };
        let faster = Fan::all().map(faster).collect::<Vec<_>>();
        let mut released = kept;
        for ((fan, link), faster) in released[..FIRST_STRIP_CHANNEL]
            .iter_mut()
            .zip(&self.config.play.overrides)
            .zip(faster)
            .filter(|((_, link), _)| link.linked)
        {
            if !link.input_source.is_empty() && !faster {
                fan.input_offset = fan.input_offset.max(Override::NONE.input_offset);
            }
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
                "Sent a release of linked overrides for outputs: {0}",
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
            && let Some(refused) = drives_no_override(&settings)
        {
            return refused;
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
        let mut inputs = self.config.play.inputs.clone();
        for (part, _) in parts.iter().enumerate().filter(|(_, wanted)| **wanted) {
            let id = FanOverride::input_id(number, part);
            if !inputs.iter().any(|input| input.id == id) {
                inputs.push(override_input(id, &format!("OCTO.{fan_name}"), part, "fan"));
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
            inputs.push(override_input(
                id.clone(),
                &format!("OCTO.{strip_name}"),
                2,
                "sun",
            ));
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
