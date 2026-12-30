mod accounts;
mod app;
mod aquaero4_alarms;
mod aquaero4_controllers;
mod aquaero4_timer;
mod deeds;
mod desktop;
mod event_log;
mod hotkeys;
mod installation;
mod login;
mod other_devices;
mod other_readings;
mod profiles;
mod rules;
mod screenshots;
mod service;
mod units;

use std::collections::BTreeMap;
use std::fs;

use coldplate_ipc::i18n::trf;
use serde::{Deserialize, Serialize};

pub use self::desktop::DesktopPage;
pub(super) use self::hotkeys::HotkeyDraft;
pub use self::login::{login_choices, login_folder, own_login_files};
pub use self::other_devices::device_key;
pub use self::other_readings::unknown_firmware;
use super::Controller;
use crate::icon::Finish;

const APP_ID: &str = "io.github.sknowledge1.Coldplate";

pub(super) const NOTICE_SCREENSHOT: i32 = 0;
pub(super) const NOTICE_EXPORTED: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TemperatureUnit {
    #[default]
    Celsius,
    Fahrenheit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowUnit {
    #[default]
    LitrePerHour,
    LitrePerMinute,
    GallonPerHour,
    GallonPerMinute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Design {
    #[default]
    Automatic,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct UiSettings {
    pub temperature: TemperatureUnit,
    pub flow: FlowUnit,
    pub desktop_page: String,
    pub icon: Finish,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub device_order: Vec<String>,
    pub language: String,
    pub design: Design,
    pub start_delay: u32,
    pub log_window: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub known_device: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub known_serial: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub known_description: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub device_removed: bool,
    pub check_updates: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub login_service: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub login_window: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub login_by: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tray_note_seen: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcuts: BTreeMap<String, Vec<String>>,
    pub zoom: u32,
    pub own_title_bar: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub star_days: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub star_day: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub star_asked: bool,
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            temperature: TemperatureUnit::default(),
            flow: FlowUnit::default(),
            desktop_page: String::new(),
            icon: Finish::default(),
            device_order: Vec::new(),
            language: String::new(),
            design: Design::default(),
            start_delay: 0,
            log_window: true,
            known_device: String::new(),
            known_serial: String::new(),
            known_description: String::new(),
            device_removed: false,
            check_updates: true,
            login_service: false,
            login_window: false,
            login_by: String::new(),
            tray_note_seen: false,
            shortcuts: BTreeMap::new(),
            zoom: 100,
            own_title_bar: true,
            star_days: 0,
            star_day: String::new(),
            star_asked: false,
        }
    }
}

impl Controller {
    pub fn icon_finish(&self) -> Finish {
        self.play.ui.icon
    }

    pub fn checks_updates(&self) -> bool {
        self.play.ui.check_updates
    }

    pub fn set_checks_updates(&mut self, on: bool) {
        self.play.ui.check_updates = on;
        self.save_ui();
    }

    pub(super) fn merge_star(&mut self) {
        let Some(stored) = self
            .play
            .ui_path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str::<UiSettings>(&text).ok())
        else {
            return;
        };
        let ui = &mut self.play.ui;
        ui.star_asked |= stored.star_asked;
        if stored.star_days > ui.star_days {
            ui.star_days = stored.star_days;
            ui.star_day = stored.star_day;
        }
    }

    pub(super) fn try_save_ui(&mut self) -> std::io::Result<()> {
        if crate::choice::held_back() {
            return Ok(());
        }
        self.merge_star();
        let Some(path) = &self.play.ui_path else {
            return Ok(());
        };
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        let text = serde_json::to_string_pretty(&self.play.ui).map_err(std::io::Error::other)?;
        let temporary = path.with_extension("json.tmp");
        if let Err(error) = fs::write(&temporary, text) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        fs::rename(temporary, path)
    }

    pub(super) fn save_ui(&mut self) {
        if let Err(error) = self.try_save_ui() {
            let path = self.play.ui_path.clone().unwrap_or_default();
            // i18n: {0} is a file, {1} what the system said went wrong
            let message = trf("Cannot save {0}: {1}", &[&path.display(), &error]);
            self.problem(&message);
        }
    }
}
