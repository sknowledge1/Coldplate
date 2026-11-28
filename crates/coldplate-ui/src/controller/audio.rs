use std::rc::Rc;

use coldplate_ipc::AUDIO_BANDS;
use coldplate_ipc::i18n::{tr, trf};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::props::{
    button_row, heading_row, note_row, number_row, picker_row, switch_row, text_row,
};
use super::{Controller, sync, sync_props};
use crate::{LevelRow, Play, PropRow};

#[derive(Default)]
pub(super) struct AudioModels {
    settings: Rc<VecModel<PropRow>>,
    bands: Rc<VecModel<f32>>,
    filters: Rc<VecModel<LevelRow>>,
}

impl AudioModels {
    pub(super) fn install(play: &Play<'_>) -> Self {
        let models = Self::default();
        play.set_audio_settings(ModelRc::from(models.settings.clone()));
        play.set_audio_bands(ModelRc::from(models.bands.clone()));
        play.set_audio_filters(ModelRc::from(models.filters.clone()));
        let names: Vec<slint::SharedString> = (0..AUDIO_BANDS.len())
            .map(|band| band_name(band).into())
            .collect();
        play.set_audio_band_names(ModelRc::from(Rc::new(VecModel::from(names))));
        models
    }
}

pub(super) fn band_name(band: usize) -> String {
    let hertz = AUDIO_BANDS[band.min(AUDIO_BANDS.len() - 1)];
    if hertz < 1000.0 {
        format!("{hertz} Hz")
    } else {
        format!("{:.1} kHz", hertz / 1000.0)
    }
}

impl Controller {
    pub(super) fn refresh_audio_settings(&mut self) {
        let audio = &self.play.service.audio;
        let bands: Vec<String> = (0..AUDIO_BANDS.len()).map(band_name).collect();
        let bands: Vec<&str> = bands.iter().map(String::as_str).collect();
        let mut rows = vec![
            switch_row("audio-enabled", &tr("Analyze audio data"), audio.enabled),
            note_row(&tr(
                "Coldplate listens to what this computer plays, through the sound server, and takes it apart \
                 into 24 bands from 18 Hz to 4.7 kHz. Nothing of the sound is kept. Each filter below, each \
                 band and the level of each channel is a value that can be shown, logged and used in the \
                 automation.",
            )),
            text_row(
                "audio-device",
                &tr("Sound source (empty: what the default output plays)"),
                &audio.device,
            ),
        ];
        for (index, filter) in audio.filters.iter().enumerate() {
            let key = |what: &str| format!("audio{index}-{what}");
            // i18n: {0} is the name of a filter of the audio analysis
            rows.push(heading_row(&trf("Filter: {0}", &[&filter.name])));
            rows.push(text_row(&key("name"), &tr("Name"), &filter.name));
            rows.push(picker_row(
                &key("from"),
                // i18n: the lowest band a filter of the audio analysis takes
                &tr("From"),
                &bands,
                usize::from(filter.first_band),
            ));
            rows.push(picker_row(
                &key("to"),
                // i18n: the highest band a filter of the audio analysis takes
                &tr("To"),
                &bands,
                usize::from(filter.last_band),
            ));
            rows.push(number_row(
                &key("sensitivity"),
                &tr("Sensitivity"),
                filter.sensitivity,
                10,
                1,
                (0.0, 100.0),
            ));
            rows.push(button_row(&key("remove"), &tr("Remove this filter")));
        }
        rows.push(button_row("audio-add", &tr("Add a filter")));
        sync_props(&self.audio.settings, rows);
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_audio_on(audio.enabled);
        }
    }

    pub(super) fn set_audio_setting(&mut self, key: &str, text: &str) {
        let audio = &mut self.play.service.audio;
        match key {
            "audio-enabled" => audio.enabled = text == "1",
            "audio-device" => audio.device = text.trim().chars().take(200).collect(),
            "audio-add" => {
                // i18n: the name a new filter of the audio analysis is given
                let filter = audio.new_filter(&tr("Filter"));
                audio.filters.push(filter);
            }
            _ => {
                let Some((index, what)) = key
                    .strip_prefix("audio")
                    .and_then(|rest| rest.split_once('-'))
                    .and_then(|(index, what)| Some((index.parse::<usize>().ok()?, what)))
                else {
                    return;
                };
                if index >= audio.filters.len() {
                    return;
                }
                let band = || text.trim().parse::<u8>().ok().map(|band| band.min(23));
                let filter = &mut audio.filters[index];
                match what {
                    "name" if !text.trim().is_empty() => {
                        filter.name = text.trim().chars().take(60).collect();
                    }
                    "from" => {
                        if let Some(band) = band() {
                            filter.first_band = band;
                            filter.last_band = filter.last_band.max(band);
                        }
                    }
                    "to" => {
                        if let Some(band) = band() {
                            filter.last_band = band;
                            filter.first_band = filter.first_band.min(band);
                        }
                    }
                    "sensitivity" => {
                        if let Ok(tenths) = text.trim().parse::<f64>() {
                            filter.sensitivity = (tenths / 10.0).clamp(0.0, 100.0);
                        }
                    }
                    "remove" => {
                        audio.filters.remove(index);
                    }
                    _ => {
                        self.refresh_audio_settings();
                        return;
                    }
                }
            }
        }
        self.send_service();
        self.refresh_audio_settings();
    }

    pub(super) fn refresh_audio_levels(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let latest = self.history.back().map(|moment| moment.host.as_slice());
        let level = |id: &str| -> f32 {
            self.host_sensors
                .iter()
                .position(|sensor| sensor.id == id)
                .and_then(|place| latest?.get(place).copied().flatten())
                .map_or(0.0, |hundredths| hundredths as f32 / 10_000.0)
        };
        let play = window.global::<Play>();
        play.set_audio_left(level("audio/left"));
        play.set_audio_right(level("audio/right"));
        let bands: Vec<f32> = (0..AUDIO_BANDS.len())
            .map(|band| level(&format!("audio/band{band}")))
            .collect();
        sync(&self.audio.bands, bands);
        let filters: Vec<LevelRow> = self
            .play
            .service
            .audio
            .filters
            .iter()
            .map(|filter| LevelRow {
                name: filter.name.as_str().into(),
                level: level(&format!("audio/filter{}", filter.id)),
            })
            .collect();
        sync(&self.audio.filters, filters);
    }
}
