use std::collections::BTreeMap;

use coldplate_engine::readings::{Family, Source};
use coldplate_ipc::i18n::{tr, trc, trf};
use coldplate_proto::versions::{self, Known};
use slint::{ComponentHandle, Model};

use super::super::{Controller, sync};

pub fn unknown_firmware(known: &Known, firmware: u16) -> String {
    if known.knows(firmware) {
        return String::new();
    }
    // i18n: above the settings of a device whose firmware version {0} Coldplate has never seen
    trf(
        "Coldplate does not know firmware {0}. Check each value before saving.",
        &[&firmware],
    )
}

fn origin(device: &crate::OtherDevice) -> Option<(Source, Known)> {
    let serial = device.serial.as_str();
    if serial.is_empty() {
        return None;
    }
    Some(if device.aquaero {
        (Source::aquaero_usb(serial, ""), versions::AQUAERO)
    } else if device.quadro {
        (Source::quadro(serial), versions::QUADRO)
    } else if device.d5next {
        (Family::D5_NEXT.source(serial), versions::D5_NEXT)
    } else if device.highflow {
        (
            Family::HIGHFLOW_NEXT.source(serial),
            versions::HIGH_FLOW_NEXT,
        )
    } else if device.farbwerk {
        (Family::FARBWERK_360.source(serial), versions::FARBWERK_360)
    } else if device.farbwerk_usb {
        (Family::FARBWERK_USB.source(serial), versions::FARBWERK_USB)
    } else if device.flow_meter {
        (Family::HIGHFLOW_USB.source(serial), versions::HIGH_FLOW_USB)
    } else if device.poweradjust {
        (
            Family::POWERADJUST_3.source(serial),
            versions::POWERADJUST_3,
        )
    } else if device.xt {
        (
            Family::AQUASTREAM_XT.source(serial),
            versions::AQUASTREAM_XT,
        )
    } else if device.aquastream {
        (
            Family::AQUASTREAM.source(serial),
            versions::AQUASTREAM_ULTIMATE,
        )
    } else {
        return None;
    })
}

fn source(device: &crate::OtherDevice) -> Option<Source> {
    let serial = device.serial.as_str();
    if serial.is_empty() {
        None
    } else if device.leakshield {
        Some(Family::LEAKSHIELD.source(serial))
    } else if device.ampinel {
        Some(Family::AMPINEL.source(serial))
    } else {
        origin(device).map(|(source, _)| source)
    }
}

fn aquaero4_heat_readings(
    status: &coldplate_ipc::Aquaero4Status,
    row: impl Fn(String, String) -> crate::DeviceReading,
) -> Vec<crate::DeviceReading> {
    use coldplate_proto::aquaero4::FLOW_INPUT_FAN;

    let mut rows = Vec::new();
    let Some(measurements) = status.heat else {
        return rows;
    };
    let temperature = |index: u8| {
        let index = usize::from(index);
        match status.sensors.get(index) {
            None => tr("Unknown"),
            Some(name) if name.is_empty() => trf("Sensor {0}", &[&(index + 1)]),
            Some(name) => name.clone(),
        }
    };
    for (number, measurement) in (1..).zip(measurements) {
        let Some(inputs) = measurement else {
            continue;
        };
        let cold = temperature(inputs.cold);
        let warm = temperature(inputs.warm);
        let flow = if inputs.second_flow {
            status
                .fans
                .get(FLOW_INPUT_FAN)
                .filter(|name| status.fan_4_measures_flow && !name.is_empty())
                .cloned()
                .unwrap_or_else(|| tr("Flow 2"))
        } else if status.flow.is_empty() {
            tr("Flow")
        } else {
            status.flow.clone()
        };
        let name = trf("Power measurement {0}", &[&number]);
        let mut reading = row(format!("heat{number}"), name);
        if !inputs.available || reading.missing {
            reading.value = "—".into();
            reading.missing = false;
        }
        // i18n: the stored names of two temperature sensors and a flow sensor
        reading.hint = trf("{0} (cold), {1} (warm), {2} (flow)", &[&cold, &warm, &flow]).into();
        rows.push(reading);
    }
    if let Some(first) = rows.first_mut() {
        // i18n: heat carried by the coolant, measured in watts
        first.heading = tr("Heat").into();
    }
    if let Some(last) = rows.last_mut() {
        last.hint.push_str("\n");
        last.hint.push_str(&tr(
            "The aquaero calculates this from flow and two temperatures. Treat it as a rough value.",
        ));
    }
    rows
}

impl Controller {
    fn listed_folder(&self, source: Source) -> Option<String> {
        let prefix = format!("host/{}", source.prefix);
        self.catalogue
            .iter()
            .any(|info| info.id.starts_with(&prefix))
            .then_some(source.folder)
    }

    fn show_facts(&self, app: &crate::App, device: Option<&crate::OtherDevice>) {
        let origin = device.and_then(origin);
        let read =
            |key: &str| self.reading_raw(&format!("host/{}{key}", origin.as_ref()?.0.prefix));
        let whole = |key: &str| read(key).map(|value| value as u16);
        let supply = device
            .filter(|d| d.quadro)
            .and_then(|_| read("supply"))
            .map(|volts| format!("{volts:.2} V"));
        let firmware = whole("firmware")
            .or_else(|| device.and_then(|d| d.firmware.parse().ok()))
            .or_else(|| self.flow_firmware())
            .or_else(|| self.farbwerk_firmware());
        let note = firmware
            .zip(origin.as_ref())
            .filter(|_| !device.is_some_and(|device| device.quadro))
            .filter(|(firmware, (_, known))| !known.knows(*firmware))
            .map(|(_, (_, known))| {
                if known.tested.is_empty() {
                    tr("Coldplate does not know this firmware.")
                } else {
                    // i18n: under the device's firmware version, shown only for a version Coldplate does not know; {0} lists version numbers such as "1021"
                    trf(
                        "Coldplate was tested on firmware {0}.",
                        &[&known.tested_text()],
                    )
                }
            });
        let text = |value: Option<u16>| value.map(|v| v.to_string()).unwrap_or_default().into();
        if let Some(device) = device.filter(|d| d.aquaero4) {
            app.set_other_firmware(device.firmware.clone());
            app.set_other_firmware_note(
                tr("Coldplate was not tested with any aquaero 4 or its firmware.").into(),
            );
        } else {
            app.set_other_firmware(text(firmware));
            app.set_other_firmware_note(note.unwrap_or_default().into());
        }
        app.set_other_profile(text(whole("profile")));
        app.set_other_supply(supply.unwrap_or_default().into());
        let usb = device
            .and_then(source)
            .and_then(|source| self.listed_folder(source));
        let listed = device
            .map(|d| d.folder.to_string())
            .filter(|folder| !folder.is_empty());
        let folders: Vec<_> = usb
            .filter(|_| device.is_some_and(|d| d.hwmon))
            .into_iter()
            .chain(listed)
            .map(|folder| format!("{} › {folder}", tr("This computer")))
            .collect();
        app.set_other_folders(folders.join("\n").into());
    }

    fn silent_fan(&self, device: &crate::OtherDevice, number: usize) -> crate::FanReadings {
        // i18n: a row on a controller's page; {0} is the number of the fan
        let label = trf("Fan {0}", &[&number]);
        let none = slint::SharedString::from("—");
        crate::FanReadings {
            number: number as i32,
            name: if device.aquaero {
                self.aquaero_names(&device.serial).fan(number)
            } else {
                self.channel_label(&format!("fan{number}"), &label)
            }
            .into(),
            link: self
                .aquabus_fan_link(device, number)
                .unwrap_or_default()
                .into(),
            speed: none.clone(),
            speed_fraction: -1.0,
            controller: none.clone(),
            output: none.clone(),
            output_fraction: -1.0,
            watts: -1.0,
            volts: -1.0,
            amps: -1.0,
            voltage: none.clone(),
            current: none.clone(),
            power: none,
            ..Default::default()
        }
    }

    pub(in crate::controller) fn refresh_other_readings(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if window.get_page() != crate::Page::OtherDevice {
            self.leak = None;
            self.clear_quadro();
            self.clear_aquaero();
            self.clear_d5();
            self.clear_aquaero4();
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
        let aquaero4 = device
            .filter(|device| device.reading.is_empty())
            .and_then(|device| device.aquaero4.clone());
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
        self.follow_aquaero4(&app, selected.as_ref(), aquaero4.as_ref());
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
        self.show_facts(&app, selected.as_ref());
        self.show_quadro_feed(&app);
        self.show_aquaero_feed(&app);
        self.show_aquaero_names(&app, selected.as_ref());
        let mut rows = Vec::new();
        let mut fans = BTreeMap::<usize, crate::FanReadings>::new();
        let mut aux = Vec::new();
        let mut live = [false; coldplate_proto::aquaero::FAN_COUNT];
        app.set_monitor_boards(self.play.service.monitor.boards);
        if let (Some(device), Some(status)) = (&selected, &aquaero4) {
            rows = self.aquaero4_readings(&device.prefix, status);
            self.refresh_aquaero4_page(device, status);
            if app.get_other_view() == crate::DeviceView::Alarms {
                self.refresh_aquaero4_alarms(device, status);
            }
        } else if let Some(device) = selected.as_ref().filter(|device| device.hwmon) {
            if self.play.service.monitor.boards && !device.prefix.is_empty() {
                rows = self.kernel_readings(&device.prefix);
            }
        } else if let Some(device) = selected
            .as_ref()
            .filter(|device| !device.prefix.is_empty() && device.reading.is_empty())
        {
            if device.quadro {
                self.show_quadro_sources(&device.prefix);
            }
            if device.aquaero && (device.aquaero_read_only || !device.aquaero_monitor) {
                for number in 1..=live.len() {
                    fans.insert(number, self.silent_fan(device, number));
                }
            }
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
                if device.quadro && ["temp", "flow", "soft"].iter().any(|k| slot.starts_with(k)) {
                    continue;
                }
                let reading = self.reading(&info.id);
                let value = self.value_text(info, reading).into();
                let raw = || {
                    self.reading_raw(&info.id)
                        .map_or(-1.0, |value| value as f32)
                };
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
                    let row = fans
                        .entry(number)
                        .or_insert_with(|| self.silent_fan(device, number));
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
                            row.output = if device.quadro {
                                let mut whole = info.clone();
                                whole.decimals = 0;
                                self.value_text(&whole, reading.map(f64::round)).into()
                            } else {
                                value
                            };
                            row.output_fraction = self
                                .reading_raw(&info.id)
                                .map_or(-1.0, |percent| (percent / 100.0) as f32);
                        }
                        "voltage" => {
                            row.voltage = value;
                            row.volts = raw();
                        }
                        "current" => {
                            row.current = value;
                            row.amps = raw();
                        }
                        "power" => {
                            row.power = value;
                            row.watts = raw();
                        }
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
                        name: info.name.clone().into(),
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
        self.show_channel_history();
        sync(&self.models.aquaero_aux, aux);
    }

    fn aquaero4_reading(&self, prefix: &str, key: &str, name: String) -> crate::DeviceReading {
        let id = format!("{prefix}{key}");
        let reading = self.reading(&id);
        crate::DeviceReading {
            name: name.into(),
            value: self
                .info(&id)
                .map(|info| self.value_text(info, reading))
                .unwrap_or_default()
                .into(),
            missing: reading.is_none(),
            ..Default::default()
        }
    }

    pub(super) fn aquaero4_flow(status: &coldplate_ipc::Aquaero4Status) -> crate::Aquaero4Flow {
        use coldplate_proto::aquaero4::FLOW_INPUT_FAN;

        let Some(flow) = &status.flow_settings else {
            return crate::Aquaero4Flow::default();
        };
        let count = |value: u16| match value {
            0 => tr("Unknown (0)"),
            n => n.to_string(),
        };
        let mut shown = crate::Aquaero4Flow {
            ready: true,
            name: status.flow.as_str().into(),
            impulses: count(flow.impulses).into(),
            display_unit: if status.flow_unit_unconfirmed {
                "l/min"
            } else {
                "l/h"
            }
            .into(),
            ..Default::default()
        };
        if flow.unknown_bits != 0 {
            shown.unknown = format!("0x{:04X}", flow.unknown_bits).into();
        }
        if let Some(impulses) = flow.second_impulses {
            shown.second = true;
            if let Some(name) = status.fans.get(FLOW_INPUT_FAN) {
                shown.second_name = name.as_str().into();
            }
            shown.second_impulses = count(impulses).into();
            shown.check_power = flow.check_power;
        }
        shown
    }

    fn aquaero4_readings(
        &self,
        prefix: &str,
        status: &coldplate_ipc::Aquaero4Status,
    ) -> Vec<crate::DeviceReading> {
        let row = |key: String, name: String| self.aquaero4_reading(prefix, &key, name);
        let named = |name: Option<&String>, other: String| {
            name.filter(|name| !name.is_empty())
                .cloned()
                .unwrap_or(other)
        };
        let mut rows: Vec<_> = status
            .connected
            .iter()
            .map(|&number| {
                let stored = status.sensors.get(usize::from(number).wrapping_sub(1));
                let name = named(stored, trf("Sensor {0}", &[&number]));
                row(format!("temp{number}"), name)
            })
            .collect();
        if let Some(first) = rows.first_mut() {
            first.heading = tr("Temperature Inputs").into();
        }
        let flow = row("flow".to_owned(), named(Some(&status.flow), tr("Flow")));
        rows.push(crate::DeviceReading {
            heading: tr("Flow").into(),
            hint: if status.flow_unit_unconfirmed {
                tr(
                    "This aquaero 4 is set to litres per minute. The unit of its reading is unconfirmed, so Coldplate shows no number.",
                )
                .into()
            } else {
                slint::SharedString::default()
            },
            ..flow
        });
        rows.extend(aquaero4_heat_readings(status, row));
        for (number, name) in (1..).zip(&status.fans) {
            let used = number == 4 && status.fan_4_measures_flow;
            rows.push(crate::DeviceReading {
                heading: named(Some(name), trf("Fan {0}", &[&number])).into(),
                hint: if used {
                    tr("This fan input is used as a flow sensor.").into()
                } else {
                    slint::SharedString::default()
                },
                ..row(format!("fan{number}/speed"), tr("Rotation speed"))
            });
            // i18n: a value stored on an aquaero 4 for one fan, in percent; the fan's real output is not known
            let power = tr("Set power (stored setting)");
            rows.push(row(format!("set-power/fan{number}"), power));
        }
        rows
    }

    pub(super) fn aquaero4_aquabus(
        &self,
        prefix: &str,
        status: &coldplate_ipc::Aquaero4Status,
    ) -> Vec<crate::DeviceReading> {
        let mut rows = Vec::new();
        let Some(bus) = &status.aquabus else {
            return rows;
        };
        let row = |key: &str, name: String| self.aquaero4_reading(prefix, key, name);
        for (n, connected) in (1..).zip(bus.pumps) {
            if connected {
                let key = format!("aquastream{n}");
                rows.push(crate::DeviceReading {
                    heading: format!("aquastream {n}").into(),
                    ..row(&format!("{key}/current"), tr("Current"))
                });
                rows.push(row(&format!("{key}/voltage"), tr("Voltage")));
                rows.push(row(
                    &format!("{key}/power"),
                    trc("hardware monitor", "Power"),
                ));
            }
        }
        if bus.tubemeter {
            rows.push(crate::DeviceReading {
                heading: "tubemeter".into(),
                // i18n: the height of the coolant in a reservoir, in mm
                ..row("tubemeter/level", tr("Level"))
            });
        }
        for (n, connected) in (1..).zip(bus.multiswitches) {
            if connected {
                rows.push(crate::DeviceReading {
                    name: format!("multiswitch {n}").into(),
                    value: tr("Connected").into(),
                    ..Default::default()
                });
            }
        }
        rows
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
