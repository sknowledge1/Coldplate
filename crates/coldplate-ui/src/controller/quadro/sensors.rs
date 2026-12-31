use coldplate_proto::quadro::{Setting, Settings, TemperatureSensor};
use slint::ComponentHandle;

use super::super::{Controller, flow_choice, flow_pulses, flow_sensor_names};
use crate::{App, DeviceView, SensorSetup};

impl Controller {
    pub(in crate::controller) fn calibrate_setup(&mut self, input: i32, value: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup()
            || app.get_naming()
            || self.quadro.view != Some(DeviceView::Sensors)
        {
            return;
        }
        let setting = match input {
            4 => Setting::FlowPulsesPerLitre,
            5 => Setting::FlowCorrection,
            _ => match TemperatureSensor::new(input as usize) {
                Some(sensor) => Setting::TemperatureOffset(sensor),
                None => return,
            },
        };
        self.set_setup(&app, setting, value);
    }

    pub(in crate::controller) fn set_setup_flow_sensor(
        &mut self,
        sensor: i32,
        coolant: i32,
        fittings: i32,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup()
            || app.get_naming()
            || self.quadro.view != Some(DeviceView::Sensors)
        {
            return;
        }
        self.quadro.flow_small_fittings = fittings == 1;
        let pulses = flow_pulses(sensor, coolant, fittings);
        self.quadro.flow_other = pulses.is_none();
        match pulses {
            Some(pulses) => self.set_setup(&app, Setting::FlowPulsesPerLitre, pulses),
            None => self.show_setup(&app),
        }
    }
}

pub(super) fn sensors(settings: &Settings, small_fittings: bool, other: bool) -> SensorSetup {
    let offsets: Vec<_> = TemperatureSensor::all()
        .map(|sensor| settings.get(Setting::TemperatureOffset(sensor)))
        .collect();
    let pulses = settings.get(Setting::FlowPulsesPerLitre);
    let flow = flow_choice(pulses, small_fittings, other);
    SensorSetup {
        offsets: offsets.as_slice().into(),
        pulses,
        correction: settings.get(Setting::FlowCorrection),
        flow_sensors: flow_sensor_names().as_slice().into(),
        flow_sensor: flow.sensor,
        coolant: flow.coolant,
        fittings: flow.fittings,
        minds_fittings: flow.minds_fittings,
        address: i32::from(settings.aquabus_address()),
    }
}
