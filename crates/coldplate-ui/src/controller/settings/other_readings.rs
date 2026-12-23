use std::collections::BTreeMap;

use coldplate_ipc::i18n::{tr, trf};
use slint::{ComponentHandle, Model};

use super::super::{Controller, sync};

impl Controller {
    pub(in crate::controller) fn refresh_other_readings(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if window.get_page() != crate::Page::OtherDevice {
            self.leak = None;
            self.clear_quadro();
            self.clear_aquaero();
            self.clear_d5();
            self.clear_xt();
            self.clear_farbwerk();
            self.clear_flow();
            return;
        }
        let app = window.global::<crate::App>();
        let selected = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize);
        self.follow_aquaero(&app, selected.as_ref());
        self.follow_quadro(&app, selected.as_ref());
        self.show_aquabus_link(&app, selected.as_ref());
        let device = self
            .seen
            .iter()
            .filter(|d| !d.supported)
            .nth(app.get_other_selected() as usize);
        app.set_can_add_linux_page(device.is_some_and(|d| self.can_add_linux_page(d)));
        app.set_can_add_aquaero_page(device.is_some_and(|d| self.can_add_aquaero_page(d)));
        app.set_farbwerk360_readings(
            selected
                .as_ref()
                .filter(|d| {
                    d.farbwerk && d.usb_problem.is_empty() && self.play.service.monitor.boards
                })
                .and_then(|d| self.farbwerk360_readings(&d.serial))
                .unwrap_or_default(),
        );
        app.set_farbwerk_usb_readings(
            selected
                .as_ref()
                .filter(|d| {
                    d.farbwerk_usb && d.usb_problem.is_empty() && self.play.service.monitor.boards
                })
                .and_then(|d| self.farbwerk_usb_readings(&d.serial))
                .unwrap_or_default(),
        );
        app.set_flow_meter_readings(
            selected
                .as_ref()
                .filter(|d| {
                    d.flow_meter && d.usb_problem.is_empty() && self.play.service.monitor.boards
                })
                .and_then(|d| self.flow_meter_readings(&d.serial))
                .unwrap_or_default(),
        );
        app.set_ampinel_readings(
            selected
                .as_ref()
                .filter(|d| {
                    d.ampinel && d.usb_problem.is_empty() && self.play.service.monitor.boards
                })
                .and_then(|d| self.ampinel_readings(&d.serial))
                .unwrap_or_default(),
        );
        app.set_poweradjust_readings(
            selected
                .as_ref()
                .filter(|d| {
                    d.poweradjust && d.usb_problem.is_empty() && self.play.service.monitor.boards
                })
                .and_then(|d| self.poweradjust_readings(&d.serial))
                .unwrap_or_default(),
        );
        app.set_aquastream_readings(
            selected
                .as_ref()
                .filter(|d| {
                    d.aquastream && d.usb_problem.is_empty() && self.play.service.monitor.boards
                })
                .and_then(|d| self.aquastream_readings(&d.serial, d.xt))
                .unwrap_or_default(),
        );
        app.set_d5_readings(
            selected
                .as_ref()
                .filter(|d| {
                    d.d5next && d.usb_problem.is_empty() && self.play.service.monitor.boards
                })
                .and_then(|d| self.d5_readings(&d.serial))
                .unwrap_or_default(),
        );
        app.set_leak_readings(
            selected
                .as_ref()
                .filter(|d| {
                    d.leakshield && d.usb_problem.is_empty() && self.play.service.monitor.boards
                })
                .and_then(|d| self.leak_readings(&d.serial))
                .unwrap_or_default(),
        );
        self.show_leak_feed(&app, selected.as_ref());
        self.follow_d5(&app, selected.as_ref());
        self.follow_xt(&app, selected.as_ref());
        self.follow_farbwerk(&app, selected.as_ref());
        self.follow_flow(&app, selected.as_ref());
        app.set_high_flow_readings(
            selected
                .as_ref()
                .filter(|d| {
                    d.highflow && d.usb_problem.is_empty() && self.play.service.monitor.boards
                })
                .and_then(|d| self.high_flow_readings(&d.serial))
                .unwrap_or_default(),
        );
        self.follow_volume(&app, selected.as_ref());
        self.show_quadro_feed(&app);
        let mut rows = Vec::new();
        let mut fans = BTreeMap::<usize, crate::FanReadings>::new();
        let mut aux = Vec::new();
        let mut live = [false; coldplate_proto::aquaero::FAN_COUNT];
        app.set_monitor_boards(self.play.service.monitor.boards);
        if let Some(device) = selected.as_ref().filter(|device| device.hwmon) {
            if self.play.service.monitor.boards && !device.prefix.is_empty() {
                rows = self.kernel_readings(&device.prefix);
            }
        } else if let Some(device) = selected
            .as_ref()
            .filter(|device| !device.prefix.is_empty() && device.reading.is_empty())
        {
            let mut last_group = "";
            let readings = if device.aquaero {
                self.aquaero_readings(&device.serial, &device.prefix)
            } else {
                self.catalogue
                    .iter()
                    .filter_map(|info| Some((info.id.strip_prefix(device.prefix.as_str())?, info)))
                    .collect()
            };
            for (slot, info) in readings {
                if device.quadro && slot.starts_with("soft") && self.reading_raw(&info.id).is_none()
                {
                    continue;
                }
                let reading = self.reading(&info.id);
                let value = self.value_text(info, reading).into();
                if device.aquaero && slot.starts_with("aux/") {
                    aux.push(crate::DeviceReading {
                        name: info.name.clone().into(),
                        value,
                        missing: reading.is_none(),
                        ..Default::default()
                    });
                } else if let Some((fan, part)) = slot
                    .strip_prefix("fan")
                    .and_then(|rest| rest.split_once('/'))
                    && let Ok(number) = fan.parse::<usize>()
                {
                    let row = fans.entry(number).or_insert_with(|| {
                        // i18n: a row on a controller's page; {0} is the number of the fan
                        let label = trf("Fan {0}", &[&number]);
                        crate::FanReadings {
                            number: number as i32,
                            name: self.channel_label(&format!("fan{number}"), &label).into(),
                            link: self
                                .aquabus_fan_link(device, number)
                                .unwrap_or_default()
                                .into(),
                            ..Default::default()
                        }
                    });
                    match part {
                        "speed" => {
                            if device.aquaero && (1..=live.len()).contains(&number) {
                                live[number - 1] = reading.is_some();
                            }
                            row.speed = value;
                            row.speed_scale = self.speed_display(&info.id, info.scale as i32);
                            row.speed_fraction = self
                                .reading_raw(&info.id)
                                .filter(|_| row.speed_scale.top > 0)
                                .map_or(-1.0, |rpm| (rpm / f64::from(row.speed_scale.top)) as f32);
                        }
                        "controller" => row.controller = value,
                        "output" => {
                            row.output = value;
                            row.output_fraction = self
                                .reading_raw(&info.id)
                                .map_or(-1.0, |percent| (percent / 100.0) as f32);
                        }
                        "voltage" => row.voltage = value,
                        "current" => row.current = value,
                        "power" => row.power = value,
                        _ => {}
                    }
                } else {
                    let group = slot
                        .split_once('/')
                        .map_or(slot, |(group, _)| group)
                        .trim_end_matches(|c: char| c.is_ascii_digit());
                    let heading = if device.aquaero && group != last_group {
                        last_group = group;
                        match group {
                            "temp" => tr("Temperature Inputs"),
                            "soft" => tr("Software Sensors"),
                            "virtual" => tr("Virtual Sensors"),
                            "aquabus" => "aquabus".to_owned(),
                            "amplifier" => tr("Fan Amplifiers"),
                            "flow" => tr("Flow"),
                            "pump" => tr("Aquabus Pumps"),
                            _ => String::new(),
                        }
                    } else {
                        String::new()
                    };
                    let hint = if device.aquaero
                        && slot == "flow2"
                        && self.reading_raw(&info.id) == Some(0.0)
                    {
                        // i18n: under Flow 2 on an aquaero's Sensors page while it reads zero; "input" is the aquaero's second flow sensor input
                        tr(
                            "A zero can also mean that this input is switched off. Check the input setting on the aquaero and whether coolant is actually flowing.",
                        )
                    } else {
                        String::new()
                    };
                    rows.push(crate::DeviceReading {
                        heading: heading.into(),
                        name: if device.quadro {
                            self.channel_label(slot, &info.name)
                        } else {
                            info.name.clone()
                        }
                        .into(),
                        value,
                        missing: reading.is_none(),
                        hint: hint.into(),
                    });
                }
            }
        }
        if selected.is_some_and(|device| device.aquaero) {
            let feedback = live
                .iter()
                .enumerate()
                .map(|(i, &present)| {
                    let text = match fans.get(&(i + 1)).filter(|_| present) {
                        Some(fan) => trf(
                            "Now {0}, {1}, {2}, {3}, {4}",
                            &[
                                &fan.speed,
                                &fan.output,
                                &fan.voltage,
                                &fan.current,
                                &fan.power,
                            ],
                        ),
                        None => tr("No recent fan readings."),
                    };
                    slint::SharedString::from(text)
                })
                .collect::<Vec<_>>();
            app.set_aquaero_feedback(feedback.as_slice().into());
        }
        sync(&self.models.other_readings, rows);
        sync(&self.models.other_fans, fans.into_values().collect());
        sync(&self.models.aquaero_aux, aux);
    }

    fn kernel_readings(&self, prefix: &str) -> Vec<crate::DeviceReading> {
        let mut groups = [Vec::new(), Vec::new(), Vec::new()];
        let inputs: Vec<_> = self
            .catalogue
            .iter()
            .filter_map(|info| Some((info.id.strip_prefix(prefix)?, info)))
            .collect();
        let ids: Vec<_> = inputs
            .iter()
            .filter_map(|(_, info)| info.id.strip_prefix("host/"))
            .collect();
        for (key, info) in inputs {
            if let Some(id) = info.id.strip_prefix("host/")
                && coldplate_engine::host::raw_duplicate(id, &ids)
            {
                continue;
            }
            let kind = key.trim_end_matches(|c: char| c.is_ascii_digit());
            let group = match kind {
                "temp" => 1,
                "fan" | "power" | "curr" | "in" => 2,
                _ => 0,
            };
            let reading = self.reading(&info.id);
            let mut format = info.clone();
            format.decimals = match kind {
                "fan" => 0,
                "quality" | "power" | "in" | "curr" => 2,
                _ => info.decimals,
            };
            let value = self.value_text(&format, reading);
            groups[group].push(crate::DeviceReading {
                name: self.flow_reading_label(key, &info.name).into(),
                value: value.into(),
                missing: reading.is_none(),
                ..Default::default()
            });
        }
        for (group, title) in
            groups
                .iter_mut()
                .zip([tr("Coolant"), tr("Temperatures"), tr("Speed and Power")])
        {
            if let Some(first) = group.first_mut() {
                first.heading = title.into();
            }
        }
        groups.into_iter().flatten().collect()
    }
}
