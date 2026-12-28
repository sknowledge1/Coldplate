use coldplate_ipc::Aquaero4Status;
use coldplate_proto::aquaero4::Controller as Stored;
use coldplate_proto::aquaero4::controllers::{FanSettings, SensorSettings, Shown};
use slint::{Model, ModelRc, VecModel};

use super::super::{Controller, sync};
use super::TemperatureUnit;
use crate::{Aquaero4FanRow, Aquaero4Page, Aquaero4SensorRow};

fn keep<T: Clone + PartialEq + 'static>(shown: &ModelRc<T>, now: &ModelRc<T>) {
    if let Some(rows) = shown.as_any().downcast_ref::<VecModel<T>>() {
        sync(rows, now.iter().collect());
    }
}

impl Controller {
    pub(super) fn aquaero4_page(&self, prefix: &str, status: &Aquaero4Status) -> Aquaero4Page {
        let Some(controllers) = &status.controllers else {
            return Aquaero4Page::default();
        };
        let name = |names: &[String], index: usize| names.get(index).cloned().unwrap_or_default();
        let fans: Vec<_> = controllers
            .fans
            .iter()
            .enumerate()
            .map(|(index, fan)| FanSettings {
                name: name(&status.fans, index),
                mode: fan.mode,
                sensors: fan.sensors,
                fixed_rpm: fan.fixed_rpm,
            })
            .collect();
        let sensors: Vec<_> = (1..)
            .zip(controllers.sensors.iter().enumerate())
            .map(|(number, (index, sensor))| SensorSettings {
                name: name(&status.sensors, index),
                connected: status.connected.contains(&number),
                controller: Stored {
                    start_decidegrees: sensor.start_decidegrees,
                    full_power_decidegrees: sensor.full_power_decidegrees,
                    hysteresis: sensor.hysteresis,
                    target_decidegrees: sensor.target_decidegrees,
                    delay: sensor.delay,
                    factor: sensor.factor,
                },
            })
            .collect();
        let live = |key: &str| {
            let id = format!("{prefix}{key}");
            let reading = self.reading(&id)?;
            Some(self.value_text(self.info(&id)?, Some(reading)))
        };
        let rows = Shown {
            fahrenheit: self.play.ui.temperature == TemperatureUnit::Fahrenheit,
            live: &live,
        }
        .rows(&fans, &sensors, status.fan_4_measures_flow);
        let fans: Vec<_> = rows
            .fans
            .into_iter()
            .map(|row| Aquaero4FanRow {
                name: row.name.into(),
                speed: row.speed.into(),
                control: row.control.into(),
                follows: row.follows.into(),
                note: row.note.into(),
            })
            .collect();
        let sensors: Vec<_> = rows
            .sensors
            .into_iter()
            .map(|row| Aquaero4SensorRow {
                name: row.name.into(),
                reading: row.reading.into(),
                start: row.start.into(),
                full_power: row.full_power.into(),
                target: row.target.into(),
                hysteresis: row.hysteresis.into(),
                fans: row.fans.into(),
                note: row.note.into(),
            })
            .collect();
        Aquaero4Page {
            ready: true,
            profile: status.profile.map_or(0, |number| i32::from(number) + 1),
            flow: Self::aquaero4_flow(status),
            aquabus_ready: status.aquabus.is_some(),
            bus_error: status
                .aquabus
                .as_ref()
                .is_some_and(|bus| bus.transmission_error),
            unknown_device: status.aquabus.as_ref().is_some_and(|bus| bus.unknown),
            devices: self.aquaero4_aquabus(prefix, status).as_slice().into(),
            fans: fans.as_slice().into(),
            sensors: sensors.as_slice().into(),
            two_sensors: rows.two_sensors,
            uses_start: rows.uses_start,
            unclear: rows.unclear,
        }
    }

    pub(super) fn refresh_aquaero4_page(
        &self,
        device: &crate::OtherDevice,
        status: &Aquaero4Status,
    ) {
        let now = self.aquaero4_page(&device.prefix, status);
        keep(&device.aquaero4_page.fans, &now.fans);
        keep(&device.aquaero4_page.sensors, &now.sensors);
        keep(&device.aquaero4_page.devices, &now.devices);
    }
}
