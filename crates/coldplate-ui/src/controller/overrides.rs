use coldplate_ipc::i18n::{tr, tr_later, tr_static, trf};
use coldplate_ipc::pumps::{Worked, reads_set_power};
use coldplate_ipc::values::{self, Source};
use coldplate_ipc::{FanOverride, Request};
use coldplate_proto::octo::NameSlot;
use slint::ComponentHandle;

use super::props::{linked_row, note_row, number_row, picker_row, refusing, scale_row, switch_row};
use super::{Awaiting, Controller, sync_props};
use crate::{Octo, PropRow};

pub(super) const PARTS: [&str; 3] = [
    tr_later("Input offset"),
    tr_later("Output offset"),
    tr_later("Output scale"),
];
const TAKE_AWAY: [&str; 3] = [
    tr_later("Take the Input Offset Away"),
    tr_later("Take the Output Offset Away"),
    tr_later("Take the Output Scale Away"),
];

pub(super) const SOURCES: [&str; 3] = ["input-source", "output-source", "scale-source"];

/// What a row of the dialog changes by itself.
pub(super) fn edited(over: &mut FanOverride, key: &str, text: &str) -> bool {
    let number = |unit: f64| Some(text.trim().parse::<f64>().ok()? / unit);
    match key {
        "input" => over.input_offset = number(10.0).unwrap_or(over.input_offset),
        "output" => over.output_offset = number(10.0).unwrap_or(over.output_offset),
        "scale" => over.output_scale = number(1000.0).unwrap_or(over.output_scale),
        "source" => over.linked = text == "1",
        "input-source" if text == "remove" => over.input_source.clear(),
        "output-source" if text == "remove" => over.output_source.clear(),
        "scale-source" if text == "remove" => over.scale_source.clear(),
        "reset" => {
            *over = FanOverride {
                linked: over.linked,
                ..FanOverride::default()
            }
        }
        _ => return false,
    }
    true
}

/// Lets a part of an override follow a value.
pub(super) fn follow(over: &mut FanOverride, part: usize, id: &str) {
    over.linked = true;
    *[
        &mut over.input_source,
        &mut over.output_source,
        &mut over.scale_source,
    ][part] = id.to_string();
}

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
            self.play.confirmed_worked(),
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
                // i18n: {0} is a software sensor name, {1} its number, {2} the button “Take the Data Source Away”. The arrows show how to remove its source.
                Some(sensor) => trf(
                    "Check the fallback power first. Then choose Sensors → {0} (software sensor {1}) → {2}.",
                    &[
                        &names.get(NameSlot::SoftwareSensor(sensor)),
                        &sensor.number(),
                        &tr("Take the Data Source Away"),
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
        }
        if !pumps.is_empty() {
            pumps.insert(0, tr(
                "The unverified poweradjust 3 output reading can affect pump speed. \
                 Before removing a link, check that the underlying controller can run the pump safely without it.",
            ));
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
        rows.extend(self.override_rows(&over));
        rows.push(note_row(&tr(
                "The device works with (controller(source + input offset) + output offset) \u{d7} output scale. \
                 A fan that uses the settings of another takes no override of its own.",
            )));
        rows.push(note_row(&tr(
            "The sum in the brackets counts for at most 100 % before the scale.",
        )));
        sync_props(&self.override_settings, rows);
    }

    /// The rows for where an override's parts come from, and for the parts.
    pub(super) fn override_rows(&self, over: &FanOverride) -> Vec<PropRow> {
        let mut rows = vec![picker_row(
            "source",
            // i18n: where the offsets and the scale of a fan's override come from
            &tr("Source"),
            // i18n: where an override's values come from: typed in here, or taken from a value
            &[tr_static("Input"), tr_static("Data source")],
            usize::from(over.linked),
        )];
        if over.linked {
            let sources = [&over.input_source, &over.output_source, &over.scale_source];
            let keys = ["input", "output", "scale"];
            for (((part, take_away), source), key) in
                PARTS.iter().zip(TAKE_AWAY).zip(sources).zip(keys)
            {
                rows.push(linked_row(
                    &format!("{key}-source"),
                    &tr(part),
                    self.value_path(source),
                    &tr(take_away),
                ));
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
        rows
    }

    pub(super) fn set_override_setting(&mut self, key: &str, text: &str) {
        if key == "open" {
            self.linking_override = text == "1";
            self.override_links = [false, true, false];
            self.override_draft = None;
            self.refresh_override_settings();
            return;
        }
        if self.override_picking().is_some() {
            return;
        }
        let Some((fan, mut over)) = self.drafted_override() else {
            return;
        };
        match key {
            "apply" => {
                self.override_draft = None;
                self.send_override(fan, over, None);
                return;
            }
            _ if edited(&mut over, key, text) => {}
            "input-source" | "output-source" | "scale-source" => {
                self.rgbpx.picking = false;
                self.override_pick = SOURCES.iter().position(|known| *known == key);
                if let Some(window) = self.window.upgrade() {
                    window.global::<Octo>().set_picking_override(true);
                }
                return;
            }
            "make" => {
                if !self.override_links.contains(&true) {
                    self.problem(&tr("Switch on at least one part to make an input for."));
                    return;
                }
                self.send_override(fan, over, Some(self.override_links));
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

    fn send_override(&mut self, fan: usize, over: FanOverride, links: Option<[bool; 3]>) {
        let Ok(number) = u8::try_from(fan + 1) else {
            return;
        };
        if let Some([input_offset, output_offset, output_scale]) = links {
            self.send(
                Request::LinkOverride {
                    fan: number,
                    input_offset,
                    output_offset,
                    output_scale,
                    confirmed: true,
                },
                Awaiting::Linked,
            );
            return;
        }
        self.overrides.resize(10, FanOverride::default());
        self.overrides[fan] = over.clone();
        self.send(
            Request::SetOverride {
                fan: number,
                settings: over,
                confirmed: true,
            },
            Awaiting::Override(fan),
        );
        self.refresh_override_settings();
    }

    pub(super) fn value_path(&self, id: &str) -> (String, bool) {
        let found = self.info(id);
        let path = found.or_else(|| self.gone.get(id)).map(|info| {
            let computer = tr("This computer");
            let (_, path) = super::sources::place(info);
            let folders = path.iter().filter(|folder| **folder != computer);
            let parts: Vec<&str> = folders.chain([&info.name]).map(String::as_str).collect();
            parts.join("/")
        });
        (path.unwrap_or_default(), found.is_none() && !id.is_empty())
    }

    pub(super) fn override_picking(&self) -> Option<usize> {
        let picking = self
            .window
            .upgrade()
            .is_some_and(|window| window.global::<Octo>().get_picking_override());
        let part = if let Some(part) = self.quadro.overrides.pick {
            Some(part)
        } else if self.rgbpx.picking {
            Some(2)
        } else {
            self.override_pick
        };
        part.filter(|_| picking)
    }

    pub(super) fn override_followed(&self) -> Option<String> {
        let part = self.override_picking()?;
        let over = if self.quadro.overrides.pick.is_some() {
            self.quadro.overrides.draft.clone()
        } else if self.rgbpx.picking {
            self.drafted_strip_override(self.rgbpx.override_open?)
        } else {
            self.drafted_override()?.1
        };
        let source = [over.input_source, over.output_source, over.scale_source]
            .into_iter()
            .nth(part)?;
        (over.linked && !source.is_empty()).then_some(source)
    }

    pub(super) fn override_can_follow(&self, part: usize, id: &str) -> bool {
        values::can_drive_override(id)
            && !reads_set_power(id, &[], Worked::default())
            && Source::parse(id, &self.host_sensors, &self.host_sources)
                .and_then(|source| source.unit(&self.host_sensors, &self.host_sources))
                .is_some_and(|unit| FanOverride::takes(part, unit))
    }

    pub(super) fn stop_picking_override(&mut self) {
        self.override_pick = None;
        self.rgbpx.picking = false;
        self.quadro.overrides.pick = None;
        if let Some(window) = self.window.upgrade() {
            window.global::<Octo>().set_picking_override(false);
        }
    }

    pub(super) fn pick_override(&mut self, id: &str) {
        if self.pick_quadro_override(id) || self.pick_strip_scale(id) {
            return;
        }
        let part = self.override_pick.take();
        if let Some(window) = self.window.upgrade() {
            window.global::<Octo>().set_picking_override(false);
        }
        let (Some(part), Some((fan, mut over))) = (part, self.drafted_override()) else {
            return;
        };
        if !self.override_can_follow(part, id) {
            return;
        }
        follow(&mut over, part, id);
        self.override_draft = Some((fan, over));
        self.refresh_override_settings();
    }
}
