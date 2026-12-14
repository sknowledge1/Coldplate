use coldplate_ipc::farbwerk::{self, Edit, Snapshot};
use coldplate_ipc::i18n::tr;
use coldplate_proto::checksum::seal_report;
use coldplate_proto::farbwerk360::{
    SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Setting, Settings, TemperatureSensor,
};
use coldplate_proto::octo::Effect;

pub(super) struct Device {
    settings: Settings,
    previous: Option<Settings>,
    read: Option<u32>,
}

impl Device {
    pub fn new() -> Self {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 1;
        bytes[16] = 204;
        for (index, (number, strip, first, effect)) in [
            (2, 0, 24, Effect::SingleColour),
            (1, 0, 0, Effect::Breathing),
            (3, 1, 0, Effect::Scanner),
            (5, 2, 15, Effect::RotatingRainbow),
            (4, 2, 0, Effect::Wave),
            (6, 3, 45, Effect::ColourChange),
        ]
        .into_iter()
        .enumerate()
        {
            let route = 1419 + index * 3;
            bytes[route..route + 3].copy_from_slice(&[number, strip, first]);
            let start = 19 + 70 * usize::from(number - 1);
            let record = &mut bytes[start..start + 70];
            let defaults = effect.defaults(strip, first, 15);
            record[..8].copy_from_slice(&[
                15,
                effect.code(),
                0xf0,
                0,
                0,
                defaults.flags as u8,
                255,
                255,
            ]);
            for (chunk, value) in record[22..40]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(defaults.parameters)
            {
                chunk.copy_from_slice(&value.to_be_bytes());
            }
            let colours = [
                [255, 173, 16, 215],
                [255, 115, 253, 38],
                [255, 82, 135, 255],
            ];
            for (i, chunk) in record[46..].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                chunk.copy_from_slice(&colours[(index + i) % colours.len()]);
            }
        }
        seal_report(&mut bytes);
        Self {
            settings: Settings::from_report(&bytes).expect("made-up farbwerk 360 settings"),
            previous: None,
            read: None,
        }
    }

    pub fn reading(&self, slot: &str, value: Option<i64>) -> Option<i64> {
        let sensor = TemperatureSensor::from_number(slot.strip_prefix("temp")?.parse().ok()?)?;
        Some(value? + i64::from(self.settings.get(Setting::TemperatureOffset(sensor))?))
    }

    pub fn status(&self) -> coldplate_proto::farbwerk360::Status {
        use coldplate_proto::octo::Temperature;

        let mut status = coldplate_proto::farbwerk360::Status {
            serial: (0, 12),
            firmware: 1025,
            ..Default::default()
        };
        for (sensor, (_, slot, _, _, value)) in status
            .temperatures
            .iter_mut()
            .zip(super::linux_readings().filter(|(index, ..)| *index == 3))
        {
            *sensor = self.reading(slot, value).map(|v| Temperature(v as i16));
        }
        status.software_sensors[0] = Some(Temperature(4350));
        status.software_sensors[1] = Some(Temperature(3760));
        status
    }

    pub fn answer(&mut self, query: u32, edit: Option<Edit>) -> Result<Snapshot, String> {
        if let Some(edit) = edit {
            if self.read.take() != Some(edit.read) {
                return Err(tr(
                    "The farbwerk 360 or its settings changed. Read the device again and review the change.",
                ));
            }
            let next = farbwerk::apply_edit(&self.settings, self.previous.as_ref(), &edit)?;
            self.previous = Some(std::mem::replace(&mut self.settings, next));
        }
        self.read = Some(query);
        Ok(Snapshot::new(1025, &self.settings, self.previous.as_ref()))
    }
}
