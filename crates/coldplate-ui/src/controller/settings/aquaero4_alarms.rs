use coldplate_ipc::i18n::{tr, trc, trf};
use coldplate_ipc::{Aquaero4Alarms as Settings, Aquaero4Status};
use coldplate_proto::aquaero4::alarms::{self, FLOW, MASTER, TEMPERATURE, WAVE};
use coldplate_proto::aquaero4::{FANS, FLOW_INPUT_FAN};
use slint::{Model, VecModel};

use super::super::{Controller, sync};
use crate::{Aquaero4AlarmRow, Aquaero4Alarms, Aquaero4StoredAlarm};

const DASH: &str = "—";

impl Controller {
    pub(super) fn aquaero4_alarms(
        &self,
        prefix: &str,
        status: &Aquaero4Status,
    ) -> Option<Aquaero4Alarms> {
        let settings = status.alarms.as_ref()?;
        let history: Vec<_> = settings
            .stored
            .into_iter()
            .filter_map(alarms::stored)
            .map(|(sources, time)| Aquaero4StoredAlarm {
                sources: sources.into(),
                time: time.into(),
            })
            .collect();
        let rows = self.alarm_rows(prefix, status, settings);
        Some(Aquaero4Alarms {
            ready: true,
            summary: alarms::summary(settings.switches, settings.word).into(),
            off: settings.switches & MASTER == 0,
            raised: settings.word != 0,
            rows: rows.as_slice().into(),
            wait: match settings.shutdown_delay {
                0 => tr("None, at once"),
                seconds @ 1..=180 => trf("{0} s", &[&seconds]),
                _ => tr("Unknown"),
            }
            .into(),
            relay: match settings.relay_seconds {
                255 => tr("permanently"),
                seconds => trf("{0} s", &[&seconds]),
            }
            .into(),
            history: history.as_slice().into(),
        })
    }

    pub(super) fn refresh_aquaero4_alarms(
        &self,
        device: &crate::OtherDevice,
        status: &Aquaero4Status,
    ) {
        if let Some(settings) = &status.alarms
            && let Some(rows) = device
                .aquaero4_alarms
                .rows
                .as_any()
                .downcast_ref::<VecModel<Aquaero4AlarmRow>>()
        {
            sync(rows, self.alarm_rows(&device.prefix, status, settings));
        }
    }

    fn alarm_rows(
        &self,
        prefix: &str,
        status: &Aquaero4Status,
        settings: &Settings,
    ) -> Vec<Aquaero4AlarmRow> {
        let reading = |key: &str| {
            let id = format!("{prefix}{key}");
            self.info(&id).zip(self.reading(&id)).map_or_else(
                || DASH.to_owned(),
                |(info, value)| self.value_text(info, Some(value)),
            )
        };
        let mut rows = Vec::new();
        for bit in alarms::visible_sources(settings.switches, settings.word) {
            let mut name = alarms::source(bit);
            let mut value = DASH.to_owned();
            if bit < FANS {
                if let Some(stored) = status.fans.get(bit).filter(|name| !name.is_empty()) {
                    name = trf("{0} ({1})", &[&name, stored]);
                }
                if bit != FLOW_INPUT_FAN || !status.fan_4_measures_flow {
                    value = reading(&format!("fan{}/speed", bit + 1));
                }
            } else if bit == FLOW {
                if !status.flow.is_empty() {
                    name = trf("{0} ({1})", &[&name, &status.flow]);
                }
                if !status.flow_unit_unconfirmed {
                    value = reading("flow");
                }
            }
            let enabled = if settings.switches & (1 << bit) != 0 {
                tr("On")
            } else {
                tr("Off")
            };
            let limited = (FLOW..=WAVE).contains(&bit);
            rows.push(Aquaero4AlarmRow {
                // i18n: {0} is an alarm source, {1} is On or Off
                name: trf("{0}, {1}", &[&name, &enabled]).into(),
                reading: value.into(),
                trigger: match bit {
                    TEMPERATURE => trc("alarm", "Above"),
                    FLOW..=WAVE => trc("alarm", "Below"),
                    _ => DASH.to_owned(),
                }
                .into(),
                limit: if !limited {
                    DASH.into()
                } else if settings.has_limit[bit - FLOW] {
                    tr("Set on the device").into()
                } else {
                    "0".into()
                },
                reported: settings.word & (1 << bit) != 0,
            });
            if bit == TEMPERATURE {
                for (index, limit) in settings.temperatures.iter().enumerate() {
                    let number = index + 1;
                    let connected = status.connected.contains(&(number as u8));
                    if !connected && limit.is_none() {
                        continue;
                    }
                    let name = status
                        .sensors
                        .get(index)
                        .filter(|name| !name.is_empty())
                        .cloned()
                        .unwrap_or_else(|| trf("Sensor {0}", &[&number]));
                    rows.push(Aquaero4AlarmRow {
                        name: name.into(),
                        reading: if connected {
                            reading(&format!("temp{number}"))
                        } else {
                            tr("Not connected")
                        }
                        .into(),
                        trigger: trc("alarm", "Above").into(),
                        limit: limit
                            .map_or_else(
                                || tr("None"),
                                |raw| self.device_temperature_text(Some(i32::from(raw) * 10)),
                            )
                            .into(),
                        reported: false,
                    });
                }
            }
        }
        rows
    }
}
