use coldplate_ipc::i18n::{tr, tr_later, tr_static, trf};
use coldplate_ipc::pumps::{Marks, UnprovenOutput, affected_pump};
use coldplate_ipc::values::{self, Source};
use coldplate_ipc::{FanOverride, Request};
use coldplate_proto::octo::{Fan, NameSlot, SoftwareSensor};
use slint::ComponentHandle;

use super::alarms::AlarmWait;
use super::props::{
    button_row, note_row, number_row, picker_row, refusing, scale_row, switch_row, value_row,
};
use super::{Awaiting, Controller, sync_props};
use crate::Octo;

const PARTS: [&str; 3] = [
    tr_later("Input offset"),
    tr_later("Output offset"),
    tr_later("Output scale"),
];
const TAKE_AWAY: [&str; 3] = [
    tr_later("Take the Input Offset Away"),
    tr_later("Take the Output Offset Away"),
    tr_later("Take the Output Scale Away"),
];

impl Controller {
    pub(super) fn overrides_arrived(&mut self, overrides: Vec<FanOverride>, trim: f64) {
        self.trim = trim;
        self.confirmed_overrides.clone_from(&overrides);
        self.overrides = overrides;
        self.refresh_static();
    }

    pub(super) fn refresh_poweradjust_warning(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();
        let (Some(settings), Some(names)) = (&self.confirmed, &self.names_confirmed) else {
            octo.set_poweradjust_warning("".into());
            return;
        };
        let links = coldplate_ipc::pumps::poweradjust_links(
            settings,
            names,
            &self.pump_marks,
            &self.confirmed_overrides,
            &self.host_sources,
            self.play.confirmed_sensors(),
        );
        let output = |fan| {
            let name = names.get(NameSlot::Fan(fan));
            if name.trim().is_empty() {
                trf("output {0}", &[&fan.number()])
            } else {
                // i18n: {0} is the name of a fan output, {1} its number
                trf("output {1} ({0})", &[&name, &fan.number()])
            }
        };
        let mut pumps = Vec::new();
        let mut routes = Vec::new();
        let mut why = Vec::new();
        for link in links {
            if link.sensor.is_none() && !settings.mode(link.fan).controls_itself() {
                continue;
            }
            let pump = output(link.pump);
            let fan = output(link.fan);
            let affected = if link.fan == link.pump {
                // i18n: {0} identifies a pump output
                trf("The pump on {0} uses this reading.", &[&pump])
            } else {
                // i18n: {0} identifies a pump output and {1} the fan it follows
                trf("The pump on {0} follows {1}.", &[&pump, &fan])
            };
            if !pumps.contains(&affected) {
                pumps.push(affected);
            }
            let route = match link.sensor {
                // i18n: {0} is a software sensor name, {1} its number. The arrows show how to remove its source.
                Some(sensor) => trf(
                    "Check the fallback power first. Then choose Sensors → {0} (software sensor {1}) → Data source → None.",
                    &[
                        &names.get(NameSlot::SoftwareSensor(sensor)),
                        &sensor.number(),
                    ],
                ),
                // i18n: {0} identifies a fan output, {1} is a button such as “Take the Output Scale Away”
                None => trf(
                    "Choose Fans → {0} → Controller override → Set Up… → {1} → Apply the Override.",
                    &[&fan, &tr(TAKE_AWAY[link.part])],
                ),
            };
            if !routes.contains(&route) {
                routes.push(route);
            }
            if !why.contains(&link.output) {
                why.push(link.output);
            }
        }
        if !pumps.is_empty() {
            for output in why {
                pumps.insert(0, tr(match output {
                    UnprovenOutput::Poweradjust3 => tr_later(
                        "The unverified poweradjust 3 output reading can affect pump speed. \
                         Before removing a link, check that the underlying controller can run the pump safely without it.",
                    ),
                    UnprovenOutput::Aquaero4SetPower => tr_later(
                        "“Set power” of an aquaero 4, a stored setting, can affect pump speed. \
                         Before removing a link, check that the underlying controller can run the pump safely without it.",
                    ),
                }));
            }
            pumps.extend(routes);
        }
        octo.set_poweradjust_warning(pumps.join("\n").into());
    }

    fn selected_override(&self) -> Option<(usize, FanOverride)> {
        let fan = self.selected_fan()?.index();
        Some((fan, self.overrides.get(fan).cloned().unwrap_or_default()))
    }

    fn drafted_override(&self) -> Option<(usize, FanOverride)> {
        let (fan, over) = self.selected_override()?;
        match &self.override_draft {
            Some((drafted, draft)) if *drafted == fan => Some((fan, draft.clone())),
            _ => Some((fan, over)),
        }
    }

    pub(super) fn refresh_override_settings(&mut self) {
        let Some((_, over)) = self.drafted_override() else {
            sync_props(&self.override_settings, Vec::new());
            return;
        };
        let mut rows = Vec::new();
        if self.linking_override {
            rows.push(note_row(&tr(
                "Makes an input value in the automation for each part switched on here and links it. \
                 The inputs can then be set from overview pages and the tray.",
            )));
            for (index, part) in PARTS.iter().enumerate() {
                rows.push(switch_row(
                    &format!("make-{index}"),
                    &tr(part),
                    self.override_links[index],
                ));
            }
            sync_props(&self.override_settings, rows);
            return;
        }
        if self.trim != 0.0 {
            // i18n: {0} is a number of percent with its sign, such as -20. "Back to 0" is a button on the web page
            rows.push(note_row(&trf(
                "The web page changes the output of all fans by {0} %. Choose Back to 0 there, or turn off the web page.",
                &[&format!("{:+}", self.trim)],
            )));
        }
        rows.push(picker_row(
            "source",
            // i18n: where the offsets and the scale of a fan's override come from
            &tr("Source"),
            // i18n: where an override's values come from: typed in here, or taken from a value
            &[tr_static("Input"), tr_static("Data source")],
            usize::from(over.linked),
        ));
        if over.linked {
            let sources = [&over.input_source, &over.output_source, &over.scale_source];
            let keys = ["input", "output", "scale"];
            for (((part, take_away), source), key) in
                PARTS.iter().zip(TAKE_AWAY).zip(sources).zip(keys)
            {
                let name = if source.is_empty() {
                    "---".to_string()
                } else {
                    self.info(source)
                        .map_or_else(|| source.clone(), |info| info.title.clone())
                };
                rows.push(value_row(&format!("{key}-source"), &tr(part), &name));
                if !source.is_empty() {
                    rows.push(button_row(&format!("{key}-clear"), &tr(take_away)));
                }
            }
        } else {
            rows.push(refusing(number_row(
                "input",
                &tr("Input offset in K"),
                over.input_offset,
                10,
                1,
                (-100.0, 100.0),
            )));
            rows.push(refusing(number_row(
                "output",
                &tr("Output offset in %"),
                over.output_offset,
                10,
                1,
                (-100.0, 100.0),
            )));
            rows.push(scale_row(over.output_scale));
        }
        rows.push(note_row(&tr(
                "The device works with (controller(source + input offset) + output offset) \u{d7} output scale. \
                 A fan that uses the settings of another takes no override of its own.",
            )));
        rows.push(note_row(&tr(
            "The sum in the brackets counts for at most 100 % before the scale.",
        )));
        sync_props(&self.override_settings, rows);
    }

    pub(super) fn set_override_setting(&mut self, key: &str, text: &str) {
        if key == "open" {
            self.linking_override = text == "1";
            self.override_links = [false, true, false];
            self.override_draft = None;
            self.refresh_override_settings();
            return;
        }
        let Some((fan, mut over)) = self.drafted_override() else {
            return;
        };
        let number = text.trim().parse::<f64>().ok();
        if matches!(key, "input" | "output" | "scale") {
            let Some((_, mut draft)) = self.drafted_override() else {
                return;
            };
            match key {
                "input" => {
                    draft.input_offset = number.map_or(draft.input_offset, |tenths| tenths / 10.0);
                }
                "output" => {
                    draft.output_offset =
                        number.map_or(draft.output_offset, |tenths| tenths / 10.0);
                }
                _ => {
                    draft.output_scale =
                        number.map_or(draft.output_scale, |thousandths| thousandths / 1000.0);
                }
            }
            self.override_draft = Some((fan, draft));
            self.refresh_override_settings();
            return;
        }
        match key {
            "apply" => {
                self.override_draft = None;
                self.send_override(fan, over, None, false);
                return;
            }
            "source" => over.linked = text == "1",
            "input-clear" => over.input_source.clear(),
            "output-clear" => over.output_source.clear(),
            "scale-clear" => over.scale_source.clear(),
            "reset" => over = FanOverride::default(),
            "input-source" | "output-source" | "scale-source" => {
                self.rgbpx.picking = false;
                self.override_pick = ["input-source", "output-source", "scale-source"]
                    .iter()
                    .position(|known| *known == key);
                if let Some(window) = self.window.upgrade() {
                    window.global::<Octo>().set_picking_override(true);
                }
                self.refresh_rows();
                return;
            }
            "make" => {
                if !self.override_links.contains(&true) {
                    self.problem(&tr("Switch on at least one part to make an input for."));
                    return;
                }
                self.send_override(fan, over, Some(self.override_links), false);
                return;
            }
            _ => {
                let Some(index) = key
                    .strip_prefix("make-")
                    .and_then(|index| index.parse::<usize>().ok())
                    .filter(|index| *index < 3)
                else {
                    self.refresh_override_settings();
                    return;
                };
                self.override_links[index] = text == "1";
                self.refresh_override_settings();
                return;
            }
        }
        self.override_draft = Some((fan, over));
        self.refresh_override_settings();
    }

    pub(super) fn send_override(
        &mut self,
        fan: usize,
        over: FanOverride,
        links: Option<[bool; 3]>,
        confirmed: bool,
    ) {
        let Ok(number) = u8::try_from(fan + 1) else {
            return;
        };
        if !confirmed && let Some(pump) = self.slowed_pump(fan, &over, links) {
            self.ask_about_alarms(
                AlarmWait::Override { fan, over, links },
                &affected_pump(pump),
            );
            return;
        }
        if let Some([input_offset, output_offset, output_scale]) = links {
            self.send(
                Request::LinkOverride {
                    fan: number,
                    input_offset,
                    output_offset,
                    output_scale,
                    confirmed,
                },
                Awaiting::Other,
            );
            return;
        }
        self.overrides.resize(10, FanOverride::default());
        self.overrides[fan] = over.clone();
        self.send(
            Request::SetOverride {
                fan: number,
                settings: over,
                confirmed,
            },
            Awaiting::Override(fan),
        );
        self.refresh_override_settings();
    }

    fn slowed_pump(&self, fan: usize, over: &FanOverride, links: Option<[bool; 3]>) -> Option<Fan> {
        let (settings, names) = (self.confirmed.as_ref()?, self.names_confirmed.as_ref()?);
        let output = Fan::from_number(fan + 1)?;
        let now = self
            .confirmed_overrides
            .get(fan)
            .cloned()
            .unwrap_or_default();
        let next = match links {
            Some(parts) => now.linked_to_inputs(output.number() as u8, parts),
            None => over.clone(),
        };
        Marks::new(settings, names, &self.pump_marks).slowed_by_override(output, &now, &next)
    }

    pub(super) fn send_host_source(&mut self, sensor: u8, source: Option<String>, confirmed: bool) {
        let lines = if confirmed {
            Vec::new()
        } else {
            self.slowed_by_source(sensor, source.as_deref())
        };
        if !lines.is_empty() {
            self.ask_about_alarms(AlarmWait::Source { sensor, source }, &lines.join("\n"));
            return;
        }
        self.names_in_flight += 1;
        self.send(
            Request::SetSoftwareSensor {
                sensor,
                source,
                confirmed,
            },
            Awaiting::Name,
        );
    }

    fn slowed_by_source(&self, sensor: u8, next: Option<&str>) -> Vec<String> {
        let (Some(settings), Some(names), Some(sensor)) = (
            self.confirmed.as_ref(),
            self.names_confirmed.as_ref(),
            SoftwareSensor::from_number(usize::from(sensor)),
        ) else {
            return Vec::new();
        };
        let now = self
            .host_sources
            .get(sensor.index())
            .and_then(Option::as_deref);
        Marks::new(settings, names, &self.pump_marks).slowed_by_source(
            sensor,
            now,
            next,
            &self.host_sensors,
        )
    }

    pub(super) fn override_picking(&self) -> Option<usize> {
        let picking = self
            .window
            .upgrade()
            .is_some_and(|window| window.global::<Octo>().get_picking_override());
        let part = if self.rgbpx.picking {
            Some(2)
        } else {
            self.override_pick
        };
        part.filter(|_| picking)
    }

    pub(super) fn override_can_follow(&self, part: usize, id: &str) -> bool {
        values::can_drive_override(id)
            && Source::parse(id, &self.host_sensors, &self.host_sources)
                .and_then(|source| source.unit(&self.host_sensors, &self.host_sources))
                .is_some_and(|unit| FanOverride::takes(part, unit))
    }

    pub(super) fn stop_picking_override(&mut self) {
        self.override_pick = None;
        self.rgbpx.picking = false;
        if let Some(window) = self.window.upgrade() {
            window.global::<Octo>().set_picking_override(false);
        }
        self.refresh_rows();
    }

    pub(super) fn pick_override(&mut self, id: &str) {
        if self.pick_strip_scale(id) {
            return;
        }
        let part = self.override_pick.take();
        if let Some(window) = self.window.upgrade() {
            window.global::<Octo>().set_picking_override(false);
        }
        self.refresh_rows();
        let (Some(part), Some((fan, mut over))) = (part, self.drafted_override()) else {
            return;
        };
        if !self.override_can_follow(part, id) {
            return;
        }
        over.linked = true;
        *[
            &mut over.input_source,
            &mut over.output_source,
            &mut over.scale_source,
        ][part] = id.to_string();
        self.override_draft = Some((fan, over));
        self.refresh_override_settings();
    }
}
