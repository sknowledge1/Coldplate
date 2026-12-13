use coldplate_ipc::i18n::{tr, tr_later, tr_static};
use coldplate_ipc::values::{self, Source};
use coldplate_ipc::{FanOverride, Request};
use slint::ComponentHandle;

use super::props::{
    button_row, heading_row, note_row, number_row, picker_row, refusing, switch_row, value_row,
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
    pub(super) fn overrides_arrived(&mut self, overrides: Vec<FanOverride>) {
        self.confirmed_overrides.clone_from(&overrides);
        self.overrides = overrides;
        self.refresh_static();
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
        let mut rows = vec![
            note_row(&tr(
                "The device works with (controller(source + input offset) + output offset) \u{d7} output scale. \
                 A fan that uses the settings of another takes no override of its own.",
            )),
            picker_row(
                "source",
                // i18n: where the offsets and the scale of a fan's override come from
                &tr("Source"),
                // i18n: where an override's values come from: typed in here, or taken from a value
                &[tr_static("Input"), tr_static("Data source")],
                usize::from(over.linked),
            ),
        ];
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
            rows.push(heading_row(&tr("Make Input Values and Link Them")));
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
            rows.push(button_row("make", &tr("Make Input Values and Link Them")));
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
            rows.push(refusing(number_row(
                "scale",
                &tr("Output scale"),
                over.output_scale,
                1000,
                3,
                (0.0, 10.0),
            )));
            rows.push(button_row("apply", &tr("Apply the Override")));
        }
        rows.push(button_row("reset", &tr("Reset the Override")));
        sync_props(&self.override_settings, rows);
    }

    pub(super) fn set_override_setting(&mut self, key: &str, text: &str) {
        let Some((fan, mut over)) = self.selected_override() else {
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
        let draft = self.drafted_override();
        self.override_draft = None;
        match key {
            "apply" => {
                let Some((_, draft)) = draft else {
                    return;
                };
                over = draft;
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
                let [input_offset, output_offset, output_scale] = self.override_links;
                if !(input_offset || output_offset || output_scale) {
                    self.problem(&tr("Switch on at least one part to make an input for."));
                    return;
                }
                self.send(
                    Request::LinkOverride {
                        fan: fan as u8 + 1,
                        input_offset,
                        output_offset,
                        output_scale,
                    },
                    Awaiting::Other,
                );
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
        self.send_override(fan, over);
    }

    fn send_override(&mut self, fan: usize, over: FanOverride) {
        self.overrides.resize(10, FanOverride::default());
        self.overrides[fan] = over.clone();
        self.send(
            Request::SetOverride {
                fan: fan as u8 + 1,
                settings: over,
            },
            Awaiting::Other,
        );
        self.refresh_override_settings();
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
        let (Some(part), Some((fan, mut over))) = (part, self.selected_override()) else {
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
        self.send_override(fan, over);
    }
}
