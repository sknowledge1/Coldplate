use std::collections::HashMap;
use std::rc::Rc;

use coldplate_ipc::i18n::tr;
use coldplate_ipc::quadro::Overriding;
use coldplate_ipc::{FanOverride, Request};
use coldplate_proto::quadro::STRIP_CHANNEL;
use slint::{ComponentHandle, ModelRc, VecModel};

use super::super::overrides::{PARTS, SOURCES, edited, follow};
use super::super::props::{note_row, switch_row};
use super::super::sync_props;
use super::{Awaiting, Controller};
use crate::{App, DeviceView, Octo, PropRow, QuadroOverride, QuadroOverriding};

/// The overrides of one QUADRO as the service told them.
struct Held {
    stored: Vec<FanOverride>,
    sent: Option<Vec<Overriding>>,
    reported: Option<Vec<Overriding>>,
}

/// The override whose dialog was opened last.
struct Open {
    serial: String,
    view: Option<DeviceView>,
    channel: usize,
}

#[derive(Default)]
pub(in crate::controller) struct Overrides {
    /// The service knows overrides of a QUADRO.
    pub known: bool,
    held: HashMap<String, Held>,
    open: Option<Open>,
    linking: bool,
    links: [bool; 3],
    pub draft: FanOverride,
    /// The part that a value is being chosen for.
    pub pick: Option<usize>,
    rows: Rc<VecModel<PropRow>>,
}

impl Overrides {
    pub(super) fn forget(&mut self) {
        self.held.clear();
    }

    fn stored(&self, open: &Open) -> FanOverride {
        let held = self.held.get(&open.serial);
        held.and_then(|held| held.stored.get(open.channel))
            .cloned()
            .unwrap_or_default()
    }
}

fn values(all: Option<&Vec<Overriding>>, channel: usize) -> QuadroOverriding {
    all.and_then(|all| all.get(channel))
        .map(|one| QuadroOverriding {
            known: true,
            input: one.input_offset.into(),
            output: one.output_offset.into(),
            scale: one.output_scale.into(),
        })
        .unwrap_or_default()
}

impl Controller {
    pub(in crate::controller) fn quadro_overrides_arrived(
        &mut self,
        serial: String,
        stored: Vec<FanOverride>,
        sent: Option<Vec<Overriding>>,
        reported: Option<Vec<Overriding>>,
    ) {
        let held = Held {
            stored,
            sent,
            reported,
        };
        self.quadro.overrides.held.insert(serial, held);
        self.show_quadro_overrides();
    }

    pub(super) fn show_quadro_overrides(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let overrides = &self.quadro.overrides;
        let target = self.quadro.target.as_ref().filter(|_| overrides.known);
        let rows = target.map(|target| {
            let held = overrides.held.get(&target.serial);
            let row = |channel| {
                let stored = held.and_then(|held| held.stored.get(channel));
                QuadroOverride {
                    sent: values(held.and_then(|held| held.sent.as_ref()), channel),
                    reported: values(held.and_then(|held| held.reported.as_ref()), channel),
                    typed: stored.is_some_and(|one| !one.linked && !one.is_none()),
                }
            };
            (0..=STRIP_CHANNEL).map(row).collect::<Vec<_>>()
        });
        let rows = rows.unwrap_or_default();
        window
            .global::<App>()
            .set_quadro_overrides(rows.as_slice().into());
    }

    /// Closes the dialog once the page shows something else.
    pub(super) fn follow_quadro_override(&mut self, app: &App, serial: Option<&str>) {
        let view = Some(app.get_other_view());
        let stays = |open: &Open| serial == Some(open.serial.as_str()) && view == open.view;
        if self
            .quadro
            .overrides
            .open
            .take_if(|open| !stays(open))
            .is_some()
        {
            self.stop_picking_override();
            app.set_quadro_override_open(-1);
        }
    }

    pub(in crate::controller) fn open_quadro_override(&mut self, channel: i32, links: bool) {
        let (Some(window), Some(target)) = (self.window.upgrade(), &self.quadro.target) else {
            return;
        };
        let Some(channel) = usize::try_from(channel)
            .ok()
            .filter(|channel| *channel <= STRIP_CHANNEL)
        else {
            return;
        };
        let app = window.global::<App>();
        self.quadro.overrides.open = Some(Open {
            serial: target.serial.clone(),
            view: Some(app.get_other_view()),
            channel,
        });
        app.set_quadro_override_settings(ModelRc::from(self.quadro.overrides.rows.clone()));
        app.set_quadro_override_name(self.quadro_override_name(channel).into());
        app.set_quadro_override_links(links);
        app.set_quadro_override_open(channel as i32);
        app.set_quadro_override_asked(app.get_quadro_override_asked().wrapping_add(1));
    }

    fn quadro_override_name(&self, channel: usize) -> String {
        use coldplate_proto::quadro::{Fan, NameSlot};
        let slot = Fan::new(channel).map_or(NameSlot::Strip, NameSlot::Fan);
        super::names::shown(self.quadro.names.as_ref(), slot)
    }

    fn show_quadro_override(&self) {
        let overrides = &self.quadro.overrides;
        let strip = overrides
            .open
            .as_ref()
            .is_some_and(|open| open.channel == STRIP_CHANNEL);
        let rows = if overrides.linking {
            let note = note_row(&tr(
                "Makes an input value in the automation for each part switched on here and links it. \
                 The inputs can then be set from overview pages and the tray.",
            ));
            let parts = PARTS.iter().enumerate().zip(overrides.links);
            let parts = parts
                .filter(|((part, _), _)| !strip || *part == 2)
                .map(|((part, name), on)| switch_row(&format!("make-{part}"), &tr(name), on));
            std::iter::once(note).chain(parts).collect()
        } else {
            let over = &overrides.draft;
            let mut rows = self.override_rows(over);
            if strip {
                rows.retain(|row| matches!(row.key.as_str(), "source" | "scale" | "scale-source"));
            }
            rows.push(note_row(&if strip {
                tr("The brightness of the strip is multiplied by the output scale. The QUADRO keeps it until it restarts.")
            } else {
                tr(
                    "Measured on an OCTO: (controller(source + input offset) + output offset) \u{d7} \
                     output scale. Not yet checked on a real QUADRO.",
                )
            }));
            rows
        };
        sync_props(&overrides.rows, rows);
    }

    pub(in crate::controller) fn set_quadro_override_setting(&mut self, key: &str, text: &str) {
        let Some(open) = &self.quadro.overrides.open else {
            return;
        };
        if self.quadro.overrides.pick.is_some() {
            return;
        }
        let strip = open.channel == STRIP_CHANNEL;
        let (serial, channel) = (open.serial.clone(), open.channel as u8 + 1);
        let stored = self.quadro.overrides.stored(open);
        let overrides = &mut self.quadro.overrides;
        match key {
            "open" => {
                overrides.linking = text == "1";
                overrides.links = [false, !strip, strip];
                overrides.draft = stored;
            }
            "apply" => {
                let settings = overrides.draft.clone();
                return self.send(
                    Request::SetQuadroOverride {
                        serial,
                        channel,
                        settings,
                    },
                    Awaiting::Other,
                );
            }
            "make" => {
                let [input_offset, output_offset, output_scale] = overrides.links;
                if ![input_offset, output_offset, output_scale].contains(&true) {
                    self.problem(&tr("Switch on at least one part to make an input for."));
                    return;
                }
                let name = self.quadro_override_name(usize::from(channel) - 1);
                return self.send(
                    Request::LinkQuadroOverride {
                        serial,
                        channel,
                        name,
                        input_offset,
                        output_offset,
                        output_scale,
                    },
                    Awaiting::Linked,
                );
            }
            _ if edited(&mut overrides.draft, key, text) => {}
            _ => {
                if let Some(part) = SOURCES.iter().position(|known| *known == key) {
                    overrides.pick = Some(part);
                    if let Some(window) = self.window.upgrade() {
                        window.global::<Octo>().set_picking_override(true);
                    }
                    return;
                }
                let part = key.strip_prefix("make-").and_then(|part| part.parse().ok());
                if let Some(link) = part.and_then(|part: usize| overrides.links.get_mut(part)) {
                    *link = text == "1";
                }
            }
        }
        self.show_quadro_override();
    }

    pub(in crate::controller) fn pick_quadro_override(&mut self, id: &str) -> bool {
        let Some(part) = self.quadro.overrides.pick else {
            return false;
        };
        self.stop_picking_override();
        if self.override_can_follow(part, id) {
            follow(&mut self.quadro.overrides.draft, part, id);
            self.show_quadro_override();
        }
        true
    }
}
