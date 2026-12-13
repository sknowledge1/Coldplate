use coldplate_ipc::aquaero::{Control, Mode, Output, Snapshot, software_state_name, source_name};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AquaeroStatus, Request};
use coldplate_proto::aquaero::{
    FLAG_FUSE, FLAG_HOLD_MINIMUM_POWER, FLAG_START_BOOST, TemperatureSource, USB_PRODUCT_ID,
};
use slint::{ComponentHandle, SharedString};

use super::{Awaiting, Controller};
use crate::{App, AquaeroCurve, AquaeroRow, AquaeroSetup, DeviceView, OtherDevice, PlotPoint};

#[derive(Default)]
pub(super) struct State {
    selected: Option<(String, AquaeroStatus)>,
    query: u32,
    snapshot: Option<(Snapshot, String)>,
}

fn row<const N: usize>(name: String, values: [String; N]) -> AquaeroRow {
    AquaeroRow {
        name: name.into(),
        values: values.map(SharedString::from).as_slice().into(),
    }
}

fn percent(value: u16) -> String {
    if value > 10000 {
        trf("Unknown ({0})", &[&format!("{value:#06x}")])
    } else {
        format!("{} %", f64::from(value) / 100.0)
    }
}

fn output_row(number: usize, output: Output) -> AquaeroRow {
    let mut mode = match output.mode {
        Mode::Power => tr("Power (DC)"),
        Mode::Speed => tr("Speed (DC)"),
        Mode::Pwm => "PWM".to_owned(),
        Mode::Unknown(byte) => trf("Unknown ({0})", &[&format!("{byte:#04x}")]),
    };
    let other = output.flags & !(FLAG_HOLD_MINIMUM_POWER | FLAG_FUSE | FLAG_START_BOOST);
    if other != 0 {
        mode = trf("{0}, other flags {1}", &[&mode, &format!("{other:#04x}")]);
    }
    let power = trf(
        "{0} to {1}",
        &[&percent(output.min_power), &percent(output.max_power)],
    );
    let speed = trf("{0} to {1} rpm", &[&output.min_rpm, &output.max_rpm]);
    let hold = if output.flags & FLAG_HOLD_MINIMUM_POWER != 0 {
        tr("On")
    } else {
        tr("Off")
    };
    let boost = if output.flags & FLAG_START_BOOST != 0 {
        trf(
            "{0} for {1} s",
            &[&percent(output.boost_power), &output.boost_seconds],
        )
    } else {
        tr("Off")
    };
    let fuse = if output.flags & FLAG_FUSE != 0 {
        trf("{0} mA", &[&output.fuse_ma])
    } else {
        tr("Off")
    };
    row(
        trf("Fan {0}", &[&number]),
        [mode, power, speed, hold, boost, fuse],
    )
}

fn celsius(raw: i16) -> String {
    format!("{} °C", f64::from(raw) / 100.0)
}

fn degrees(source: u16, v: i16, fahrenheit: bool) -> String {
    let c = f64::from(v) / 100.0;
    if fahrenheit
        && matches!(
            TemperatureSource::from_raw(source),
            Some(TemperatureSource::Input(_) | TemperatureSource::Expansion(_))
        )
    {
        format!("{:.2} °F", c * 1.8 + 32.0)
    } else {
        celsius(v)
    }
}

fn controller_rows(snapshot: &Snapshot, fahrenheit: bool) -> Vec<AquaeroRow> {
    let mut rows = Vec::new();
    for (i, output) in snapshot.outputs.iter().enumerate() {
        let control = output.control;
        let assigned = control != Control::None;
        if assigned && snapshot.outputs[..i].iter().any(|o| o.control == control) {
            continue;
        }
        let fans = snapshot
            .outputs
            .iter()
            .enumerate()
            .filter(|(n, o)| *n == i || (assigned && o.control == control))
            .map(|(n, _)| trf("Fan {0}", &[&(n + 1)]))
            .collect::<Vec<_>>()
            .join(", ");
        let blank = || "—".to_owned();
        let (name, source, setting) = match control {
            Control::Curve {
                number,
                source,
                start,
            } => (
                trf("Curve {0}", &[&number]),
                source_name(source),
                start.map_or_else(blank, |v| {
                    trf("Start at {0}", &[&degrees(source, v, fahrenheit)])
                }),
            ),
            Control::Pid {
                number,
                source,
                target,
            } => (
                trf("PID {0}", &[&number]),
                source_name(source),
                target.map_or_else(blank, |v| {
                    trf("Target {0}", &[&degrees(source, v, fahrenheit)])
                }),
            ),
            Control::TwoPoint { number, source } => (
                trf("Two-point {0}", &[&number]),
                source_name(source),
                blank(),
            ),
            Control::Preset { number, hundredths } => {
                (trf("Preset {0}", &[&number]), blank(), percent(hundredths))
            }
            Control::None => (tr("No controller"), blank(), tr("100 % (reported)")),
            Control::Unknown(id) => (
                trf("Unknown ({0})", &[&format!("{id:#06x}")]),
                blank(),
                blank(),
            ),
        };
        rows.push(row(fans, [name, source, setting]));
    }
    rows
}

fn local_outputs(snapshot: &Snapshot, follows: impl Fn(Control) -> bool) -> String {
    let names: Vec<_> = snapshot
        .outputs
        .iter()
        .enumerate()
        .filter(|(_, o)| follows(o.control))
        .map(|(i, _)| trf("Fan {0}", &[&(i + 1)]))
        .collect();
    if names.is_empty() {
        "—".into()
    } else {
        names.join(", ")
    }
}

fn stored_controllers(snapshot: &Snapshot, fahrenheit: bool) -> AquaeroSetup {
    let Some(bank) = snapshot.controllers.as_deref() else {
        return AquaeroSetup::default();
    };
    let temperature = |source, value: Option<i16>| {
        value.map_or_else(|| "—".to_owned(), |v| degrees(source, v, fahrenheit))
    };
    let curves = bank
        .curves
        .iter()
        .enumerate()
        .map(|(i, curve)| {
            let outputs = local_outputs(
                snapshot,
                |c| matches!(c, Control::Curve {number, ..} if usize::from(number) == i + 1),
            );
            let rows = curve
                .points
                .iter()
                .enumerate()
                .map(|(index, p)| {
                    row(
                        (index + 1).to_string(),
                        [temperature(curve.source, p.temperature), percent(p.power)],
                    )
                })
                .collect::<Vec<_>>();
            AquaeroCurve {
                source: source_name(curve.source).into(),
                start: temperature(curve.source, curve.start).into(),
                outputs: outputs.into(),
                points: plot(curve).as_slice().into(),
                rows: rows.as_slice().into(),
            }
        })
        .collect::<Vec<_>>();
    let first = (1..=bank.curves.len())
        .position(|n| {
            snapshot.outputs.iter().any(
                |o| matches!(o.control, Control::Curve {number, ..} if usize::from(number) == n),
            )
        })
        .or_else(|| bank.curves.iter().position(|c| c.source != u16::MAX))
        .unwrap_or(0);
    let targets = bank
        .targets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let outputs = local_outputs(
                snapshot,
                |c| matches!(c, Control::Pid {number, ..} if usize::from(number) == i + 1),
            );
            row(
                trf("PID {0}", &[&(i + 1)]),
                [
                    source_name(t.source),
                    temperature(t.source, t.target),
                    outputs,
                ],
            )
        })
        .collect::<Vec<_>>();
    let two_point = bank
        .two_point
        .iter()
        .enumerate()
        .map(|(i, &source)| {
            let outputs = local_outputs(
                snapshot,
                |c| matches!(c, Control::TwoPoint {number, ..} if usize::from(number) == i + 1),
            );
            row(
                trf("Two-point {0}", &[&(i + 1)]),
                [source_name(source), outputs],
            )
        })
        .collect::<Vec<_>>();
    let presets = bank
        .presets
        .iter()
        .enumerate()
        .map(|(i, &power)| {
            let outputs = local_outputs(
                snapshot,
                |c| matches!(c, Control::Preset {number, ..} if usize::from(number) == i + 1),
            );
            row(trf("Preset {0}", &[&(i + 1)]), [percent(power), outputs])
        })
        .collect::<Vec<_>>();
    let software = bank
        .software
        .iter()
        .enumerate()
        .map(|(i, sensor)| {
            row(
                trf("Software sensor {0}", &[&(i + 1)]),
                [
                    software_state_name(sensor.state),
                    sensor.fallback.map_or_else(|| "—".to_owned(), celsius),
                    trf("{0} s", &[&sensor.timeout]),
                ],
            )
        })
        .collect::<Vec<_>>();
    AquaeroSetup {
        first_curve: first as i32,
        curves: curves.as_slice().into(),
        targets: targets.as_slice().into(),
        two_point: two_point.as_slice().into(),
        presets: presets.as_slice().into(),
        software: software.as_slice().into(),
        ..Default::default()
    }
}

fn plot(curve: &coldplate_ipc::aquaero::Curve) -> Vec<PlotPoint> {
    let points = &curve.points;
    let (Some(low), Some(high)) = (points[0].temperature, points[15].temperature) else {
        return Vec::new();
    };
    if points
        .windows(2)
        .any(|pair| pair[0].temperature >= pair[1].temperature)
        || points.iter().any(|p| p.power > 10000)
    {
        return Vec::new();
    }
    let low = f32::from(low);
    let span = f32::from(high) - low;
    points
        .iter()
        .filter_map(|p| {
            Some(PlotPoint {
                x: (f32::from(p.temperature?) - low) / span,
                y: 1.0 - f32::from(p.power) / 10000.0,
            })
        })
        .collect()
}

impl Controller {
    pub(super) fn clear_aquaero(&mut self) {
        self.aquaero.snapshot = None;
        if self.aquaero.selected.take().is_some()
            && let Some(window) = self.window.upgrade()
        {
            window
                .global::<App>()
                .set_aquaero_setup(AquaeroSetup::default());
        }
    }

    pub(super) fn follow_aquaero(&mut self, app: &App, selected: Option<&OtherDevice>) {
        let current = selected
            .filter(|d| {
                d.aquaero
                    && d.reading.is_empty()
                    && !d.serial.trim().is_empty()
                    && app.get_service_connected()
                    && app.get_can_read_aquaero()
                    && matches!(
                        app.get_other_view(),
                        DeviceView::Fans | DeviceView::Controllers
                    )
            })
            .and_then(|d| {
                self.seen
                    .iter()
                    .find(|s| s.product == USB_PRODUCT_ID && s.serial == d.serial.as_str())
            })
            .and_then(|s| Some((s.serial.clone(), s.aquaero?)));
        if current != self.aquaero.selected {
            self.clear_aquaero();
            self.aquaero.selected = current;
            self.read_aquaero();
        }
    }

    pub(super) fn read_aquaero(&mut self) {
        let (Some(window), Some((serial, _))) = (self.window.upgrade(), &self.aquaero.selected)
        else {
            return;
        };
        self.aquaero.snapshot = None;
        self.aquaero.query = self.aquaero.query.wrapping_add(1);
        let query = self.aquaero.query;
        window.global::<App>().set_aquaero_setup(AquaeroSetup {
            reading: true,
            ..Default::default()
        });
        self.send(
            Request::ReadAquaeroSettings {
                serial: serial.clone(),
                query,
            },
            Awaiting::AquaeroSettings(query),
        );
    }

    pub(super) fn aquaero_failure(&self, query: u32, problem: String) {
        if query == self.aquaero.query
            && self.aquaero.selected.is_some()
            && let Some(window) = self.window.upgrade()
        {
            window.global::<App>().set_aquaero_setup(AquaeroSetup {
                problem: problem.into(),
                ..Default::default()
            });
        }
    }

    pub(super) fn aquaero_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: Result<Snapshot, String>,
    ) {
        let Some((expected, status)) = &self.aquaero.selected else {
            return;
        };
        if expected != serial || query != self.aquaero.query {
            return;
        }
        match result {
            Ok(snapshot) if snapshot.status == *status => {
                let time = chrono::Local::now().format("%H:%M:%S").to_string();
                self.aquaero.snapshot = Some((snapshot, time));
                self.show_aquaero();
            }
            Ok(_) => {
                self.aquaero_failure(query, tr("The aquaero changed. Read the settings again."))
            }
            Err(message) => self.aquaero_failure(query, message),
        }
    }

    pub(super) fn show_aquaero(&self) {
        let (Some(window), Some((snapshot, time))) =
            (self.window.upgrade(), &self.aquaero.snapshot)
        else {
            return;
        };
        let outputs: Vec<_> = snapshot
            .outputs
            .iter()
            .enumerate()
            .map(|(i, o)| output_row(i + 1, *o))
            .collect();
        let fahrenheit = self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
        window.global::<App>().set_aquaero_setup(AquaeroSetup {
            read_at: time.as_str().into(),
            firmware_note: coldplate_proto::versions::AQUAERO
                .note(snapshot.status.firmware)
                .unwrap_or_default()
                .into(),
            outputs: outputs.as_slice().into(),
            controllers: controller_rows(snapshot, fahrenheit).as_slice().into(),
            ..stored_controllers(snapshot, fahrenheit)
        });
    }
}
