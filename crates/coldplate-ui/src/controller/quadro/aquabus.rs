use std::collections::HashMap;

use coldplate_engine::readings::Source;
use coldplate_ipc::i18n::{fill, tr, trc, trf};
use coldplate_ipc::quadro::aquabus::{self, FanReading, LINK_READINGS, QUADRO_FANS};
use coldplate_ipc::values;
use coldplate_proto::devices::AQUAERO_4;
use coldplate_proto::{aquaero, quadro};

use super::super::Controller;
use crate::{App, OtherDevice};

struct Link {
    quadro: String,
    aquaero: String,
    first_slot: usize,
}

impl Link {
    fn aquaero_name(&self) -> String {
        Source::aquaero_usb(&self.aquaero, "aquaero").name
    }

    fn slots(&self) -> (usize, usize) {
        (self.first_slot + 1, self.first_slot + QUADRO_FANS)
    }
}

#[derive(Default)]
pub(in crate::controller) struct Links {
    found: Vec<Link>,
    fan_names: HashMap<String, Vec<String>>,
}

impl Controller {
    fn fan_history(&self, prefix: &str, fans: usize) -> Vec<Vec<FanReading>> {
        let source = |key: String| {
            values::Source::parse(
                &format!("host/{prefix}{key}"),
                &self.host_sensors,
                &self.host_sources,
            )
        };
        let parts: Vec<_> = (1..=fans)
            .map(|n| {
                (
                    source(format!("fan{n}/speed")),
                    source(format!("fan{n}/voltage")),
                )
            })
            .collect();
        let start = self.history.len().saturating_sub(LINK_READINGS);
        self.history
            .range(start..)
            .map(|moment| {
                let read = |part: Option<values::Source>| {
                    part.and_then(|source| source.read(moment.status.as_ref(), &moment.host))
                };
                parts
                    .iter()
                    .map(|&(rpm, volts)| FanReading {
                        rpm: read(rpm),
                        volts: read(volts),
                    })
                    .collect()
            })
            .collect()
    }

    fn single_units(&self, product: u16) -> Vec<String> {
        let serials: Vec<&str> = self
            .seen
            .iter()
            .filter(|d| d.product == product && !d.unreachable && !d.serial.trim().is_empty())
            .map(|d| d.serial.as_str())
            .collect();
        serials
            .iter()
            .filter(|serial| serials.iter().filter(|other| other == serial).count() == 1)
            .map(|serial| (*serial).to_owned())
            .collect()
    }

    fn find_aquabus_links(&mut self) {
        let quadros = self.single_units(quadro::USB_PRODUCT_ID);
        let aquaeros = self.single_units(aquaero::USB_PRODUCT_ID);
        let quadro_readings: Vec<_> = quadros
            .iter()
            .map(|serial| self.fan_history(&Source::quadro(serial).prefix, QUADRO_FANS))
            .collect();
        let aquaero_readings: Vec<_> = aquaeros
            .iter()
            .map(|serial| {
                self.fan_history(
                    &Source::aquaero_usb(serial, "aquaero").prefix,
                    aquaero::FAN_COUNT,
                )
            })
            .collect();
        self.quadro.aquabus.found = quadros
            .into_iter()
            .zip(aquabus::links(&quadro_readings, &aquaero_readings))
            .filter_map(|(quadro, link)| {
                let link = link?;
                Some(Link {
                    quadro,
                    aquaero: aquaeros[link.aquaero].clone(),
                    first_slot: link.first_slot,
                })
            })
            .collect();
        if let (Some(target), Some(_)) = (&self.quadro.target, &self.quadro.names) {
            let names = (1..=QUADRO_FANS)
                .map(|n| self.channel_label(&format!("fan{n}"), &trf("Fan {0}", &[&n])))
                .collect();
            let serial = target.serial.clone();
            self.quadro.aquabus.fan_names.insert(serial, names);
        }
    }

    fn aquabus_link(&self, quadro: &str) -> Option<&Link> {
        self.quadro
            .aquabus
            .found
            .iter()
            .find(|link| link.quadro == quadro)
    }

    pub(in crate::controller) fn show_aquabus_link(
        &mut self,
        app: &App,
        selected: Option<&OtherDevice>,
    ) {
        self.find_aquabus_links();
        let text = selected
            .filter(|device| device.quadro)
            .and_then(|device| self.aquabus_link(&device.serial))
            .map(|link| {
                let (first, last) = link.slots();
                // i18n: {0} is an aquaero with its short code; {1} and {2} are its first and last fan numbers, such as 5 and 8
                trf(
                    "Readings for fans 1–4 on this QUADRO match those for fans {1}–{2} on {0}. Check the wiring. If aquabus connects the two devices, the aquaero controls these fans.",
                    &[&link.aquaero_name(), &first, &last],
                )
            })
            .unwrap_or_default();
        app.set_quadro_aquabus_link(text.into());
    }

    pub(in crate::controller) fn aquabus_fan_link(
        &self,
        device: &OtherDevice,
        number: usize,
    ) -> Option<String> {
        if !device.aquaero {
            return None;
        }
        let link = self.quadro.aquabus.found.iter().find(|link| {
            let (first, last) = link.slots();
            link.aquaero == device.serial.as_str() && (first..=last).contains(&number)
        })?;
        let fan = number - link.first_slot;
        let name = self
            .quadro
            .aquabus
            .fan_names
            .get(&link.quadro)
            .and_then(|names| names.get(fan - 1).cloned())
            .unwrap_or_else(|| trf("Fan {0}", &[&fan]));
        // i18n: shown under an aquaero fan whose readings match a QUADRO fan; {0} is the QUADRO with its short code, {1} that QUADRO's fan
        let text = trc("fan readings", "Matches {0} · {1}");
        Some(fill(&text, &[&Source::quadro(&link.quadro).name, &name]))
    }

    pub(in crate::controller) fn aquabus_review_line(&self, quadro: &str) -> Option<String> {
        if let Some(link) = self.aquabus_link(quadro) {
            let (first, last) = link.slots();
            // i18n: {0} is an aquaero with its short code; {1} and {2} are its first and last fan numbers, such as 5 and 8; aquabus is the name of a connection between devices
            return Some(trf(
                "Readings for fans 1–4 on this QUADRO match those for fans {1}–{2} on {0}. If aquabus connects the two devices, the QUADRO stores these settings but does not apply them.",
                &[&link.aquaero_name(), &first, &last],
            ));
        }
        self.seen
            .iter()
            .any(|d| matches!(d.product, aquaero::USB_PRODUCT_ID | AQUAERO_4))
            .then(|| {
                // i18n: aquabus is the name of a connection between devices
                tr(
                    "An aquaero is connected too. A QUADRO connected to an aquaero by aquabus stores what is written, but does not act on it.",
                )
            })
    }
}
