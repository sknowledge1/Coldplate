use std::time::Instant;

use coldplate_ipc::highflow::{
    Change, ResetVolume, Snapshot, Volume, check_status, names, samples,
};
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::highflow::{
    Alarm, CalibrationPoint, Chart, NAMES_REPORT_ID, NAMES_REPORT_LEN, Names, Page,
    SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Setting, Settings, Status,
};
use coldplate_proto::octo::{Effect, Hsv, LED_RECORD_LEN, LedRecord, Temperature};

pub(super) struct Meter {
    settings: Settings,
    previous: Option<Settings>,
    names: Names,
    previous_names: Option<Names>,
    read: Option<(u32, bool)>,
    counting: Instant,
    reset: bool,
    volume_read: Option<(u32, Volume)>,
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
        let mut graph = Effect::BarGraph.defaults(0, 60, 15);
        graph.source = 6;
        let mut bars = Effect::SoundBars.defaults(0, 75, 15);
        bars.source = 28;
        let records = [
            Effect::RotatingRainbow.defaults(0, 0, 30),
            water,
            Effect::ColourChange.defaults(0, 45, 15),
            graph,
            bars,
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
            (Setting::AquabusAddress, 58),
            (Setting::UsbOverLimit, 0),
            (Setting::UsbCurrent, 500),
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
        let mut bytes = [0; NAMES_REPORT_LEN];
        bytes[0] = NAMES_REPORT_ID;
        seal_report(&mut bytes);
        let mut names = Names::from_report(&bytes).expect("made-up high flow NEXT names");
        for (slot, name) in [
            ("internal", tr_later("Loop inlet")),
            ("external", tr_later("Room")),
            ("flow", tr_later("Main loop")),
            ("conductivity", tr_later("Coolant")),
            ("power", tr_later("Radiator")),
            ("volume", tr_later("Total")),
            ("water-quality", tr_later("Water")),
            ("led1", tr_later("Case")),
            ("led2", tr_later("Reservoir")),
            ("led7", tr_later("Meter")),
            ("soft1", tr_later("CPU")),
            ("soft2", tr_later("GPU")),
        ] {
            let slot = slot.parse().expect("known meter channel");
            names
                .set(slot, &tr(name))
                .or_else(|_| names.set(slot, name))
                .expect("valid meter name");
        }
        Self {
            settings,
            previous: None,
            names,
            previous_names: None,
            read: None,
            counting: Instant::now(),
            reset: false,
            volume_read: None,
        }
    }

    fn counters(&self) -> Volume {
        let seconds = self.counting.elapsed().as_secs() + if self.reset { 0 } else { 35_684 };
        Volume {
            firmware: 1017,
            litres: (seconds * 1245 / 36000) as u32,
            impulses: (seconds * 1245 * 666 / 36000) as u32,
            seconds: seconds as u32,
        }
    }

    pub fn volume(&mut self, query: u32, reset: Option<ResetVolume>) -> Result<Volume, String> {
        if let Some(reset) = reset {
            if self
                .volume_read
                .take()
                .is_none_or(|(read, reviewed)| !reset.approved(read, reviewed, self.counters()))
            {
                return Err(tr(
                    "The high flow NEXT volume counter changed. Read it again before resetting it.",
                ));
            }
            self.counting = Instant::now();
            self.reset = true;
        }
        let counters = self.counters();
        self.volume_read = Some((query, counters));
        Ok(counters)
    }

    pub(super) fn status(&self) -> Status {
        Status {
            serial: (0, 11),
            firmware: 1017,
            supply_centivolts: Some(502),
            usb_supply_centivolts: Some(498),
            flow_decilitres_per_hour: Some(1245),
            second_flow_decilitres_per_hour: Some(1245),
            internal: self
                .reading("temp1", Some(2820))
                .map(|v| Temperature(v as i16)),
            water_quality_centipercent: self.reading("quality2", None).map(|v| v as u16),
            conductivity_deci_microsiemens: Some(349),
            ..Status::default()
        }
    }

    pub fn answer(
        &mut self,
        query: u32,
        with_names: bool,
        edit: Option<Change>,
    ) -> Result<Snapshot, String> {
        let include = with_names || matches!(edit, Some(Change::Names(_)));
        if let Some(edit) = edit {
            if self.read.take().is_none_or(|(q, had_names)| {
                q != edit.read() || (!had_names && matches!(edit, Change::Names(_)))
            }) {
                return Err(tr(
                    "The high flow NEXT or its settings changed. Read the device again and review the change.",
                ));
            }
            match edit {
                Change::Names(edit) => {
                    let after = names::renamed(&self.names, &edit.names)?;
                    self.previous_names = Some(std::mem::replace(&mut self.names, after));
                }
                Change::Settings(edit) => {
                    let status = self.status();
                    let after = edit.approved(&self.settings, Some(&samples(&status)))?;
                    check_status(&self.settings, &after, &status)?;
                    self.previous = Some(std::mem::replace(&mut self.settings, after));
                }
            }
        }
        self.read = Some((query, include));
        let mut snapshot = Snapshot::new(1017, &self.settings, self.previous.as_ref())
            .with_alarms(samples(&self.status()));
        snapshot.names = include.then(|| {
            Ok(names::Snapshot::new(
                &self.names,
                self.previous_names.as_ref(),
            ))
        });
        Ok(snapshot)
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
