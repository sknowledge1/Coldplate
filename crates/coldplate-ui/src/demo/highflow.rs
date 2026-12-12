use coldplate_ipc::highflow::{Edit, Snapshot, samples};
use coldplate_ipc::i18n::tr;
use coldplate_proto::checksum::seal_report;
use coldplate_proto::highflow::{
    Alarm, CalibrationPoint, Chart, Page, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Setting,
    Settings, Status, alarms_firing_at_once,
};
use coldplate_proto::octo::{Effect, Hsv, LED_RECORD_LEN, LedRecord, Temperature};

pub(super) struct Meter {
    settings: Settings,
    previous: Option<Settings>,
    read: Option<u32>,
}

impl Meter {
    pub fn new() -> Self {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 1;
        bytes[0x28d] = 0xf3;
        bytes[0x059] = 160;
        let mut water = Effect::ColourSwitch.defaults(0, 30, 15);
        water.source = 1;
        water.parameters[2] = 40;
        water.colours[0] = Hsv::from_rgb(0, 180, 225);
        water.colours[1] = Hsv::from_rgb(255, 106, 30);
        let mut blue = Effect::SingleColour.defaults(1, 0, 10);
        blue.colours[0] = water.colours[0];
        let records = [
            Effect::RotatingRainbow.defaults(0, 0, 30),
            water,
            Effect::ColourChange.defaults(0, 45, 15),
            LedRecord::removed(0),
            LedRecord::removed(0),
            LedRecord::removed(0),
            blue,
            LedRecord::removed(1),
        ];
        for (dest, record) in bytes[0x05c..]
            .as_chunks_mut::<LED_RECORD_LEN>()
            .0
            .iter_mut()
            .zip(records)
        {
            dest.copy_from_slice(&record.to_bytes());
        }
        seal_report(&mut bytes);
        let mut settings = Settings::from_report(&bytes).expect("made-up high flow NEXT settings");
        for (setting, value) in [
            (Setting::PageChange, 10),
            (Setting::IdleBrightness, 2),
            (Setting::AutoInvert, 1),
            (Setting::AlarmLimit(Alarm::Flow), 450),
            (Setting::AlarmLimit(Alarm::Internal), 4000),
            (Setting::AlarmLimit(Alarm::External), 4500),
            (Setting::AlarmLimit(Alarm::WaterQuality), 3000),
            (Setting::AlarmStartupDelay, 10),
            (Setting::SignalOutput, 1),
            (Setting::AlarmBlinkLed, 1),
        ] {
            settings.set(setting, value).expect("valid meter setting");
        }
        for page in Page::all().filter(|p| matches!(p.number(), 2 | 3 | 6 | 9 | 13 | 14)) {
            settings.set(Setting::Page(page), 1).expect("valid page");
        }
        for (chart, (source, interval)) in Chart::all().zip([(0, 10), (1, 50), (4, 600), (3, 3000)])
        {
            settings
                .set(Setting::ChartSource(chart), source)
                .expect("valid chart source");
            settings
                .set(Setting::ChartInterval(chart), interval)
                .expect("valid chart interval");
        }
        let rates = [200, 300, 500, 700, 1000, 1250, 1500, 2000, 2500, 3000];
        for (p, rate) in CalibrationPoint::all().zip(rates) {
            settings
                .set(Setting::CalibrationRate(p), rate)
                .expect("valid flow rate");
        }
        settings
            .set(Setting::WaterQualityFullAt, 128)
            .expect("full point");
        settings
            .set(Setting::WaterQualityZeroAt, 1651)
            .expect("empty point");
        Self {
            settings,
            previous: None,
            read: None,
        }
    }

    fn status(&self) -> Status {
        Status {
            flow_decilitres_per_hour: Some(1245),
            internal: self
                .reading("temp1", Some(2820))
                .map(|v| Temperature(v as i16)),
            water_quality_centipercent: self.reading("quality2", None).map(|v| v as u16),
            conductivity_deci_microsiemens: Some(349),
            ..Status::default()
        }
    }

    pub fn answer(&mut self, query: u32, edit: Option<Edit>) -> Result<Snapshot, String> {
        if let Some(edit) = edit {
            if self.read.take() != Some(edit.read) {
                return Err(tr(
                    "The high flow NEXT or its settings changed. Read the device again and review the change.",
                ));
            }
            let status = self.status();
            let after = edit.approved(&self.settings, Some(&samples(&status)))?;
            if !alarms_firing_at_once(&self.settings, &after, &status).is_empty() {
                return Err(tr(
                    "The new calibration could trigger an alarm or the reading is missing. Nothing was written.",
                ));
            }
            self.previous = Some(std::mem::replace(&mut self.settings, after));
        }
        self.read = Some(query);
        Ok(Snapshot::new(1017, &self.settings, self.previous.as_ref())
            .with_alarms(samples(&self.status())))
    }

    pub fn reading(&self, slot: &str, value: Option<i64>) -> Option<i64> {
        match slot {
            "temp1" => Some(value? + i64::from(self.settings.get(Setting::InternalOffset))),
            "temp2" => Some(value? + i64::from(self.settings.get(Setting::ExternalOffset))),
            "quality2" => {
                let full = self.settings.get(Setting::WaterQualityFullAt);
                let empty = self.settings.get(Setting::WaterQualityZeroAt);
                let range = empty - full;
                Some(i64::from(
                    (((empty - 349) * 10000 + range / 2) / range).clamp(0, 10000),
                ))
            }
            _ => value,
        }
    }
}
