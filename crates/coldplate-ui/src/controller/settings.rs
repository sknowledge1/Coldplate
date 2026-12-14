use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use coldplate_ipc::folders::{Folders, Place};
use coldplate_ipc::i18n::{self, tr, tr_later, tr_static, trc, trf, trn};
use coldplate_ipc::play::{MAIL_PORT, MQTT_PORT, MQTT_TEST_TOPIC};
use coldplate_ipc::telemetry;
use coldplate_ipc::values::{Source, ValueInfo};
use coldplate_ipc::{
    AccountKind, AutoRule, Compare, ControlKind, Deed, GlobalProfile, GlobalProfiles, Hotkey,
    MailAccount, MqttAccount, Request, RestartChoice, RuleCondition, Security, WhenNone,
};
use coldplate_proto::devices;
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model};

use super::play::{Pick, Tested};
use super::props::{
    SECOND_LINE, button_row, choice_row, colour_row, heading_row, icon_chosen, icon_row,
    marked_heading_row, note_row, number_row, picker_row, refusing, switch_row, text_row,
};
use super::{Awaiting, Controller, Installation, sync, sync_props};
use crate::background;
use crate::icon::{self, Finish};
use crate::pages::palette::Colour;
use crate::{EventLogRow, Pages, Play, ProfileRow, PropRow};
use coldplate_engine::events::Category;

const APP_ID: &str = "io.github.sknowledge1.Coldplate";
const MOST_DEEDS: usize = 16;

fn new_hotkey(hotkeys: &[Hotkey]) -> Hotkey {
    let next = hotkeys.len() + 1;
    let mut hotkey = Hotkey {
        id: String::new(),
        name: String::new(),
        keys: String::new(),
        actions: Vec::new(),
    };
    for number in std::iter::once(next).chain(1..next) {
        // i18n: the name a new hotkey starts with; {0} is a number
        hotkey.name = trf("Hotkey {0}", &[&number]);
        if hotkeys.iter().all(|other| other.name != hotkey.name) {
            break;
        }
    }
    for number in std::iter::once(next).chain(1..=10) {
        hotkey.keys = format!("CTRL+ALT+{}", number % 10);
        let parts = hotkey.parts();
        if hotkeys.iter().all(|other| other.parts() != parts) {
            return hotkey;
        }
    }
    hotkey.keys.clear();
    hotkey
}

fn hotkey_keys() -> Vec<String> {
    let mut keys: Vec<String> = ('A'..='Z').map(String::from).collect();
    keys.extend(('0'..='9').map(String::from));
    keys.extend((1..=24).map(|number| format!("F{number}")));
    keys.extend(
        [
            "SPACE",
            "TAB",
            "RETURN",
            "ESCAPE",
            "BACKSPACE",
            "INSERT",
            "DELETE",
            "HOME",
            "END",
            "PAGEUP",
            "PAGEDOWN",
            "LEFT",
            "RIGHT",
            "UP",
            "DOWN",
            "PAUSE",
            "PRINT",
        ]
        .map(String::from),
    );
    keys
}

pub(super) const NOTICE_SCREENSHOT: i32 = 0;
pub(super) const NOTICE_EXPORTED: i32 = 1;

fn device_profile_line(profile: u8, serial: &str) -> String {
    if serial.is_empty() {
        // i18n: {0} is the number of one of the device's own profiles
        trf("OCTO: load device profile {0}", &[&profile])
    } else {
        // i18n: {0} is the serial number of a device, {1} the number of one of its own profiles
        trf("OCTO {0}: load device profile {1}", &[&serial, &profile])
    }
}

fn device_profile_words(profile: u8, serial: &str, name: &str) -> String {
    // i18n: an action of a global profile or a hotkey; {0} is the number of one of the device's own
    // i18n: profiles. Which device follows on a second line
    let words = trf("Load device profile {0}", &[&profile]);
    let device = if serial.is_empty() {
        // i18n: the device whose profile an action loads: whichever OCTO is connected
        tr("any OCTO")
    } else {
        format!("OCTO {serial}")
    };
    let detail = if name.is_empty() {
        device
    } else {
        format!("{name} \u{b7} {device}")
    };
    format!("{words}{SECOND_LINE}{detail}")
}

fn deed_words(deed: &Deed) -> String {
    match deed {
        // i18n: {0} is the number of a global profile
        Deed::GlobalProfile { profile } => trf("Global profile {0}", &[profile]),
        Deed::DeviceProfile { profile, serial } => device_profile_line(*profile, serial),
        // i18n: {0} is an input value, {1} one of its controls
        Deed::Press { input, control } => trf("Input: {0} / {1}", &[input, control]),
        Deed::DesktopPage { page } if page.is_empty() => tr("Desktop page: close desktop pages"),
        // i18n: {0} is the name of an overview page
        Deed::DesktopPage { page } => trf("Desktop page: {0}", &[page]),
        // i18n: {0} is the name of an overview page
        Deed::ShowPage { page } => trf("Window: show page {0}", &[page]),
    }
}

fn deed_rows(rows: &mut Vec<PropRow>, prefix: &str, deeds: &[Deed], offered: &[(String, Deed)]) {
    for (place, deed) in deeds.iter().enumerate() {
        let mut names: Vec<String> = offered.iter().map(|(name, _)| name.clone()).collect();
        let chosen = offered
            .iter()
            .position(|(_, known)| known == deed)
            .unwrap_or_else(|| {
                // i18n: {0} says what a hotkey or a profile was set to do
                names.push(trf("{0} (no longer there)", &[&deed_words(deed)]));
                names.len() - 1
            });
        names.push(tr("Remove this action"));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        rows.push(picker_row(
            &format!("{prefix}do{place}"),
            &trf("Action {0}", &[&(place + 1)]),
            &names,
            chosen,
        ));
    }
    if deeds.len() < MOST_DEEDS {
        let choose = tr("Choose what to do");
        let mut names = vec![choose.as_str()];
        names.extend(offered.iter().map(|(name, _)| name.as_str()));
        rows.push(picker_row(
            &format!("{prefix}do-add"),
            &tr("Add an action"),
            &names,
            0,
        ));
    }
}

fn direct_hotkey_rows(
    rows: &mut Vec<PropRow>,
    index: usize,
    hotkey: &Hotkey,
    offered: &[(String, Deed)],
    saved: bool,
) {
    let key = |what: &str| format!("hotkey{index}-{what}");
    // i18n: shown under a hotkey from an old settings file that loads one of the device's own profiles itself
    rows.push(note_row(&tr(
        "This hotkey comes from an old settings file. Pressing it still loads a device profile. \
         To edit the hotkey, remove the device profile action first. You cannot add it back. \
         You can use a global profile to load a device profile instead.",
    )));
    for (place, deed) in hotkey.actions.iter().enumerate() {
        let words = match offered.iter().find(|(_, known)| known == deed) {
            Some((name, _)) => name.clone(),
            None if matches!(deed, Deed::DeviceProfile { .. }) => deed_words(deed),
            None => trf("{0} (no longer there)", &[&deed_words(deed)]),
        };
        // i18n: one action of a hotkey that cannot be changed; {0} is its number, {1} says what it does
        rows.push(note_row(&trf("Action {0}: {1}", &[&(place + 1), &words])));
    }
    let mut test = button_row(&key("test"), &tr("Test: Do What This Hotkey Does"));
    test.refuse = !saved;
    rows.push(test);
    let direct = hotkey
        .actions
        .iter()
        .filter(|deed| matches!(deed, Deed::DeviceProfile { .. }))
        .count();
    // i18n: a button under a hotkey from an old settings file; it takes away the hotkey's actions that load a device profile
    let label = trn(
        "Remove the Device Profile Action",
        "Remove the Device Profile Actions",
        direct,
        &[],
    );
    rows.push(button_row(&key("direct"), &label));
    rows.push(button_row(&key("remove"), &tr("Remove This Hotkey")));
}

fn inner(label: &str) -> String {
    format!("    {label}")
}

fn change_deeds(
    deeds: &mut Vec<Deed>,
    what: &str,
    choice: Option<usize>,
    offered: &[(String, Deed)],
) -> bool {
    let Some(choice) = choice else {
        return false;
    };
    if what == "do-add" {
        let Some((_, deed)) = choice.checked_sub(1).and_then(|place| offered.get(place)) else {
            return false;
        };
        if deeds.len() >= MOST_DEEDS {
            return false;
        }
        deeds.push(deed.clone());
        return true;
    }
    let Some(place) = what
        .strip_prefix("do")
        .and_then(|place| place.parse::<usize>().ok())
        .filter(|place| *place < deeds.len())
    else {
        return false;
    };
    let gone = !offered.iter().any(|(_, known)| *known == deeds[place]);
    match offered.get(choice) {
        Some((_, deed)) => {
            if deeds[place] == *deed {
                return false;
            }
            deeds[place] = deed.clone();
        }
        None if gone && choice == offered.len() => return false,
        None => {
            deeds.remove(place);
        }
    }
    true
}

const DAYS: [&str; 7] = [
    // i18n: the days of the week, shortened. They are read as well when someone writes them, so none may be part of another.
    tr_later("Mon"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Tue"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Wed"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Thu"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Fri"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Sat"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Sun"),
];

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
    pub check_updates: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub screenshot_folder: String,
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
            check_updates: true,
            screenshot_folder: String::new(),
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

pub const OWN_DEVICE: &str = "device";

fn other_note(device: &coldplate_ipc::SeenDevice) -> String {
    match device.product {
        coldplate_proto::farbwerk_usb::USB_PRODUCT_ID => {
            // i18n: coldplatectl farbwerk --serial NUMBER status is a command.
            tr(
                "Use coldplatectl farbwerk --serial NUMBER status to read the inputs and RGB levels.",
            )
        }
        coldplate_proto::highflow_usb::USB_PRODUCT_ID => {
            if !coldplate_proto::highflow_usb::is_flow_meter(&device.name) {
                return tr(
                    "The USB name does not identify a flow meter. Check the readings from Linux against your device.",
                );
            }
            if device.serial.is_empty() {
                return tr(
                    "Without a USB serial number, Coldplate can only show readings from Linux.",
                );
            }
            // i18n: coldplatectl highflow-usb --serial NUMBER status is a command.
            tr("Use coldplatectl highflow-usb --serial NUMBER status for a USB reading.")
        }
        coldplate_proto::ampinel::USB_PRODUCT_ID => {
            // i18n: coldplatectl ampinel --serial NUMBER status is a command.
            tr(
                "Use coldplatectl ampinel --serial NUMBER status for a USB reading. Coldplate cannot read alarms or change protection settings.",
            )
        }
        coldplate_proto::poweradjust3::USB_PRODUCT_ID => {
            // i18n: coldplatectl poweradjust3 --serial NUMBER status is a command.
            tr("Use coldplatectl poweradjust3 --serial NUMBER status for a USB reading.")
        }
        coldplate_proto::aquastream_xt::USB_PRODUCT_ID => {
            // i18n: coldplatectl aquastream-xt --serial NUMBER status is a command.
            tr("Use coldplatectl aquastream-xt --serial NUMBER status for a USB reading.")
        }
        coldplate_proto::aquastream::USB_PRODUCT_ID => {
            // i18n: coldplatectl aquastream-ultimate --serial NUMBER status is a command.
            tr("Use coldplatectl aquastream-ultimate --serial NUMBER status for a USB reading.")
        }
        coldplate_proto::d5next::USB_PRODUCT_ID => {
            // i18n: coldplatectl d5next --serial NUMBER is a command.
            tr(
                "Use coldplatectl d5next --serial NUMBER with status for readings, get for settings or dump to save the reports and a backup.",
            )
        }
        coldplate_proto::leakshield::USB_PRODUCT_ID => {
            // i18n: coldplatectl leakshield --serial NUMBER is a command.
            tr(
                "The two temperatures are measured on the electronics. Open Sensors to send live pump speed and flow. Use coldplatectl leakshield --serial NUMBER with status for a reading or feed to send values by hand.",
            )
        }
        coldplate_proto::aquaero::USB_PRODUCT_ID => {
            // i18n: on an aquaero's page; aquabus is the name of a connection between devices
            tr(
                "An OCTO, QUADRO or D5 NEXT connected to an aquaero by aquabus is controlled by the aquaero. What is written to it over USB then has no effect on its outputs.",
            )
        }
        coldplate_proto::quadro::USB_PRODUCT_ID => {
            // i18n: aquabus is the name of a connection between devices
            tr(
                "Use this serial number with coldplatectl quadro --serial NUMBER. If aquabus connects this QUADRO to an aquaero, the aquaero controls the outputs.",
            )
        }
        devices::AQUADUCT_II_III | devices::AQUADUCT_IV_V => tr(
            "These two generations share a USB ID. Check the label on the unit for the exact model.",
        ),
        devices::AQUAERO_4 => {
            // i18n: on an aquaero's page; aquabus is the name of a connection between devices
            tr(
                "A QUADRO connected to an aquaero by aquabus stores what is written to it over USB, but does not act on it.",
            )
        }
        devices::TUBEMETER => tr("Coldplate cannot yet read the coolant level."),
        _ if !device.kind.is_empty() && devices::legacy(device.product, &device.name).is_some() => {
            tr(
                "Coldplate identifies this multiswitch by its USB name. It cannot yet control the outputs.",
            )
        }
        _ => String::new(),
    }
}

pub fn device_key(device: &coldplate_ipc::SeenDevice) -> String {
    if !device.usb_port.is_empty() {
        format!("{:04x}:port-{}", device.product, device.usb_port)
    } else if let Some(sensors) = &device.hwmon
        && !sensors.port.is_empty()
    {
        format!("{:04x}:port-{}", device.product, sensors.port)
    } else if device.serial.is_empty() {
        format!("{:04x}:{}", device.product, device.name)
    } else if matches!(
        device.product,
        coldplate_proto::highflow_usb::USB_PRODUCT_ID
            | coldplate_proto::farbwerk_usb::USB_PRODUCT_ID
            | coldplate_proto::ampinel::USB_PRODUCT_ID
    ) {
        format!("{:04x}:sn-{}", device.product, device.serial)
    } else {
        device.serial.clone()
    }
}

pub fn device_places(order: &[String], others: &[String]) -> Vec<i32> {
    let keys: Vec<&str> = std::iter::once(OWN_DEVICE)
        .chain(others.iter().map(String::as_str))
        .collect();
    let mut places: Vec<i32> = Vec::new();
    for key in order {
        let found = keys.iter().position(|known| known == key).or_else(|| {
            ["f003", "f00a", "f015"].iter().find_map(|model| {
                let current = format!("{model}:sn-{key}");
                if order.contains(&current) {
                    return None;
                }
                keys.iter().position(|known| known == &current)
            })
        });
        if let Some(found) = found {
            let place = found as i32 - 1;
            if !places.contains(&place) {
                places.push(place);
            }
        }
    }
    for place in -1..others.len() as i32 {
        if !places.contains(&place) {
            places.push(place);
        }
    }
    places
}

fn packaging() -> (bool, Option<String>) {
    let inside_image = match (std::env::var_os("APPDIR"), std::env::current_exe()) {
        (Some(mounted), Ok(exe)) => exe.starts_with(mounted),
        _ => false,
    };
    (
        std::env::var_os("FLATPAK_ID").is_some(),
        std::env::var("APPIMAGE").ok().filter(|_| inside_image),
    )
}

pub(super) fn own_command() -> String {
    match packaging() {
        (true, _) => format!("flatpak run {APP_ID}"),
        (false, Some(image)) => format!("\"{image}\""),
        _ => std::env::current_exe().map_or_else(
            |_| "coldplate".to_string(),
            |path| format!("\"{}\"", path.display()),
        ),
    }
}

pub fn login_folder() -> Option<PathBuf> {
    Some(super::host_folder("XDG_CONFIG_HOME", ".config")?.join("autostart"))
}

pub fn login_choices() -> (bool, bool, u32) {
    let ui: UiSettings = super::config_folder()
        .and_then(|folder| fs::read_to_string(folder.join("ui.json")).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    (
        ui.login_service,
        ui.login_window,
        ui.start_delay.min(MOST_START_DELAY),
    )
}

fn autostart_file(folder: &std::path::Path) -> PathBuf {
    folder.join(format!("{APP_ID}.Service.desktop"))
}

fn worded_line(key: &str, text: &'static str) -> String {
    let mut lines = format!("{key}={text}\n");
    for language in i18n::languages() {
        let Some(catalogue) = i18n::catalogue(language.code) else {
            continue;
        };
        let said = catalogue.get(text);
        if said != text {
            let said = said.replace('\\', "\\\\").replace('\n', "\\n");
            lines.push_str(&format!("{key}[{}]={said}\n", language.code));
        }
    }
    lines
}

pub(super) const MOST_START_DELAY: u32 = 300;

fn tray_note() -> String {
    let gnome = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|part| part.eq_ignore_ascii_case("gnome"))
    });
    if gnome && std::env::var_os("FLATPAK_ID").is_some() {
        tr(
            "GNOME shows no tray icons. Coldplate keeps controlling the fans and is listed under Background \
             Apps in the quick settings, where it can also be stopped. For a tray icon, install the extension \
             \"AppIndicator and KStatusNotifierItem Support\" from extensions.gnome.org or your distribution's \
             packages, then log out and in again.",
        )
    } else if gnome {
        tr(
            "GNOME shows no tray icons. Coldplate keeps controlling the fans in the background. The Service \
             page shows whether the service runs, and its Stop button ends it. For a tray icon, install the \
             extension \"AppIndicator and KStatusNotifierItem Support\" from extensions.gnome.org or your \
             distribution's packages, then log out and in again.",
        )
    } else {
        tr(
            "This desktop shows no tray icons. Coldplate keeps controlling the fans in the background; open it \
             from the application menu.",
        )
    }
}

fn own_program() -> Vec<String> {
    match packaging() {
        (true, _) => ["flatpak", "run", APP_ID].map(String::from).to_vec(),
        (false, Some(image)) => vec![image],
        _ => vec![std::env::current_exe().map_or_else(
            |_| "coldplate".to_string(),
            |path| path.display().to_string(),
        )],
    }
}

fn service_program() -> Vec<String> {
    match packaging() {
        (true, _) => ["flatpak", "run", "--command=coldplated", APP_ID, "run"]
            .map(String::from)
            .to_vec(),
        _ => {
            let mut words = own_program();
            words.push("--service".into());
            words
        }
    }
}

fn plain_word(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-=:+,@".contains(c))
}

fn exec_word(word: &str) -> String {
    if plain_word(word) {
        return word.to_string();
    }
    let mut quoted = String::from("\"");
    for c in word.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\").replace('%', "%%")
}

fn shell_word(word: &str) -> String {
    if plain_word(word) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

fn exec_line(program: &[String], delay: u32) -> String {
    if delay == 0 {
        return program
            .iter()
            .map(|word| exec_word(word))
            .collect::<Vec<_>>()
            .join(" ");
    }
    let script = format!(
        "sleep {delay}; exec {}",
        program
            .iter()
            .map(|word| shell_word(word))
            .collect::<Vec<_>>()
            .join(" ")
    );
    format!("sh -c {}", exec_word(&script))
}

fn autostart_entry() -> String {
    let command = exec_line(&service_program(), 0);
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         {name}\
         {comment}\
         Exec={command}\n\
         Icon={APP_ID}\n\
         NoDisplay=true\n\
         X-GNOME-Autostart-enabled=true\n",
        name = worded_line("Name", tr_later("Coldplate service")),
        comment = worded_line(
            "Comment",
            tr_later("Feeds software sensors, writes the data logs and runs the automation"),
        ),
    )
}

fn app_autostart_file(folder: &std::path::Path) -> PathBuf {
    folder.join(format!("{APP_ID}.desktop"))
}

fn app_autostart_entry(delay: u32) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Coldplate\n\
         {comment}\
         Exec={command}\n\
         Icon={APP_ID}\n\
         X-GNOME-Autostart-enabled=true\n",
        comment = worded_line(
            "Comment",
            tr_later("Fan and pump control for water-cooled computers"),
        ),
        command = exec_line(&own_program(), delay),
    )
}

pub fn own_login_files() -> Vec<PathBuf> {
    let (Some(folder), (_, Some(image))) = (login_folder(), packaging()) else {
        return Vec::new();
    };
    let written = [image.clone(), exec_word(&image)];
    [app_autostart_file(&folder), autostart_file(&folder)]
        .into_iter()
        .filter(|file| {
            fs::read_to_string(file).is_ok_and(|entry| {
                entry
                    .lines()
                    .filter_map(|line| line.strip_prefix("Exec="))
                    .any(|line| written.iter().any(|word| line.contains(word.as_str())))
            })
        })
        .collect()
}

fn set_login_file(file: &std::path::Path, entry: Option<String>) -> std::io::Result<()> {
    match entry {
        Some(entry) => {
            if let Some(folder) = file.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(file, entry)
        }
        None => match fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
    }
}

const MOST_EVENT_LINES: usize = 2000;

fn seconds_of(text: &str) -> Option<u32> {
    let parts: Vec<&str> = text.trim().split(':').map(str::trim).collect();
    if parts.len() > 3 {
        return None;
    }
    let numbers: Vec<u32> = parts
        .iter()
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let at = |place: usize| numbers.get(place).copied().unwrap_or(0);
    let (hours, minutes, seconds) = (at(0), at(1), at(2));
    if hours < 24 && minutes < 60 && seconds < 60 {
        Some(hours * 3600 + minutes * 60 + seconds)
    } else {
        (hours == 24 && minutes == 0 && seconds == 0).then_some(RuleCondition::DAY)
    }
}

fn presets_row(key: &str, presets: &[u32], seconds: u32) -> PropRow {
    let texts: Vec<String> = presets
        .iter()
        .map(|preset| coldplate_ipc::play::duration_text(u64::from(*preset)))
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    PropRow {
        choice: presets
            .iter()
            .position(|preset| *preset == seconds)
            .map_or(-1, |place| place as i32),
        ..choice_row(key, "", &texts, 0)
    }
}

fn clock_text(seconds: u32) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn days_text(days: u8) -> String {
    DAYS.iter()
        .enumerate()
        .filter(|(index, _)| days & (1 << index) != 0)
        .map(|(_, day)| tr_static(day))
        .collect::<Vec<_>>()
        .join(" ")
}

const GALLONS_PER_LITRE: f64 = 0.264_172;

fn in_base_unit(unit: &str) -> Option<(f64, f64, bool)> {
    Some(match unit {
        "°C" => (1.0, 0.0, true),
        "°F" => (5.0 / 9.0, -32.0 * 5.0 / 9.0, true),
        "K" => (1.0, -273.15, true),
        "l/h" => (1.0, 0.0, false),
        "l/m" | "l/min" => (60.0, 0.0, false),
        "g/h" | "gal/h" => (1.0 / GALLONS_PER_LITRE, 0.0, false),
        "g/m" | "gal/min" => (60.0 / GALLONS_PER_LITRE, 0.0, false),
        _ => return None,
    })
}

pub(super) fn shown_in(
    unit: &'static str,
    decimals: usize,
    temperature: TemperatureUnit,
    flow: FlowUnit,
) -> (f64, f64, &'static str, usize) {
    let Some((to_base, base_offset, is_temperature)) = in_base_unit(unit) else {
        return (1.0, 0.0, unit, decimals);
    };
    let (factor, offset, shown, places) = if is_temperature {
        match temperature {
            TemperatureUnit::Celsius => (1.0, 0.0, "°C", 1),
            TemperatureUnit::Fahrenheit => (1.8, 32.0, "°F", 1),
        }
    } else {
        match flow {
            FlowUnit::LitrePerHour => (1.0, 0.0, "l/h", 1),
            FlowUnit::LitrePerMinute => (1.0 / 60.0, 0.0, "l/min", 2),
            FlowUnit::GallonPerHour => (GALLONS_PER_LITRE, 0.0, "gal/h", 1),
            FlowUnit::GallonPerMinute => (GALLONS_PER_LITRE / 60.0, 0.0, "gal/min", 2),
        }
    };
    if in_base_unit(shown) == Some((to_base, base_offset, is_temperature)) {
        return (1.0, 0.0, shown, decimals);
    }
    (
        to_base * factor,
        base_offset * factor + offset,
        shown,
        places,
    )
}

fn days_of(text: &str) -> u8 {
    let lower = text.to_lowercase();
    if lower.contains("daily") || lower.contains("every") {
        return 0b111_1111;
    }
    let mut days = 0;
    if lower.contains("weekday") {
        days |= 0b001_1111;
    }
    if lower.contains("weekend") {
        days |= 0b110_0000;
    }
    let named = |names: [&str; 7]| {
        names
            .iter()
            .enumerate()
            .filter(|(_, day)| lower.contains(&day.to_lowercase()))
            .fold(0, |days, (index, _)| days | 1 << index)
    };
    let shown = named(DAYS.map(tr_static));
    days | if shown == 0 { named(DAYS) } else { shown }
}

impl Controller {
    fn shown_as(&self, unit: &'static str, decimals: usize) -> (f64, f64, &'static str, usize) {
        shown_in(unit, decimals, self.play.ui.temperature, self.play.ui.flow)
    }

    pub(super) fn device_temperature_text(&self, hundredths: Option<i32>) -> String {
        let (factor, offset, unit, decimals) = self.shown_as("°C", 1);
        match hundredths {
            Some(value) => format!(
                "{:.decimals$} {unit}",
                f64::from(value) / 100.0 * factor + offset
            ),
            None => format!("{} {unit}", super::NO_VALUE),
        }
    }

    pub(super) fn device_flow_text(&self, tenths: u16) -> String {
        let (factor, offset, unit, decimals) = self.shown_as("l/h", 1);
        format!(
            "{:.decimals$} {unit}",
            f64::from(tenths) / 10.0 * factor + offset
        )
    }

    pub(super) fn apply_units(&mut self) {
        if let Some(window) = self.window.upgrade() {
            let units = window.global::<crate::Units>();
            units.set_fahrenheit(self.play.ui.temperature == TemperatureUnit::Fahrenheit);
            units.set_flow(match self.play.ui.flow {
                FlowUnit::LitrePerHour => 0,
                FlowUnit::LitrePerMinute => 1,
                FlowUnit::GallonPerHour => 2,
                FlowUnit::GallonPerMinute => 3,
            });
        }
        self.conversions.clear();
        for index in 0..self.catalogue.len() {
            let info = &self.catalogue[index];
            let may_be_temperature_difference = super::aquaero::slot(&info.id)
                .is_some_and(|slot| slot.starts_with("virtual") || slot.starts_with("soft"));
            if may_be_temperature_difference {
                continue;
            }
            let (factor, offset, unit, decimals) = self.shown_as(info.unit, info.decimals);
            if unit != info.unit {
                let id = info.id.clone();
                let info = &mut self.catalogue[index];
                info.unit = unit;
                info.decimals = decimals;
                info.scale = info.scale * factor + offset;
                if (factor, offset) != (1.0, 0.0) {
                    self.conversions.insert(id, (factor, offset));
                }
            }
        }
    }

    pub(super) fn reading_raw(&self, id: &str) -> Option<f64> {
        let moment = self.history.back()?;
        Source::parse(id, &self.host_sensors, &self.host_sources)?
            .read(moment.status.as_ref(), &moment.host)
    }

    pub(super) fn converted(&self, id: &str, value: f64) -> f64 {
        match self.conversions.get(id) {
            Some((factor, offset)) => value * factor + offset,
            None => value,
        }
    }

    pub(super) fn value_text(&self, info: &ValueInfo, value: Option<f64>) -> String {
        info.text(value)
    }

    fn selected_profile(&self) -> usize {
        self.window
            .upgrade()
            .and_then(|window| usize::try_from(window.global::<Play>().get_selected_profile()).ok())
            .unwrap_or(0)
            .min(self.play.profiles.profiles.len().saturating_sub(1))
    }

    fn page_names(&self) -> Vec<String> {
        use slint::Model as _;
        self.window.upgrade().map_or_else(Vec::new, |window| {
            window
                .global::<Pages>()
                .get_pages()
                .iter()
                .map(|page| page.name.to_string())
                .collect()
        })
    }

    fn deeds_offered(&self, for_hotkey: bool) -> Vec<(String, Deed)> {
        let mut offered = Vec::new();
        if for_hotkey {
            for (index, profile) in self.play.profiles.profiles.iter().enumerate() {
                offered.push((
                    // i18n: {0} is the name of a global profile
                    trf("Global profile: {0}", &[&profile.name]),
                    Deed::GlobalProfile {
                        profile: index as u8 + 1,
                    },
                ));
            }
        } else {
            let serial = self
                .device
                .as_ref()
                .map(|device| device.serial.clone())
                .filter(|serial| !serial.is_empty());
            let any_device = serial.is_none()
                || self.play.profiles.profiles.iter().any(|profile| {
                    profile.actions.iter().any(
                        |deed| matches!(deed, Deed::DeviceProfile { serial, .. } if serial.is_empty()),
                    )
                });
            let serials = serial.into_iter().chain(any_device.then(String::new));
            for serial in serials {
                for profile in 1..=4 {
                    offered.push((
                        device_profile_words(profile, &serial, self.own_profile_name(profile)),
                        Deed::DeviceProfile {
                            profile,
                            serial: serial.clone(),
                        },
                    ));
                }
            }
        }
        for input in &self.play.inputs {
            for control in &input.controls {
                if control.kind == ControlKind::Action {
                    offered.push((
                        // i18n: {0} is the name of an input value, {1} of one of its controls
                        trf("Input: {0} \u{2013} {1}", &[&input.name, &control.name]),
                        Deed::Press {
                            input: input.id.clone(),
                            control: control.id.clone(),
                        },
                    ));
                }
            }
        }
        offered.push((
            tr("Desktop page: close desktop pages"),
            Deed::DesktopPage {
                page: String::new(),
            },
        ));
        let pages = self.page_names();
        for page in &pages {
            offered.push((
                trf("Desktop page: {0}", &[page]),
                Deed::DesktopPage { page: page.clone() },
            ));
        }
        if !for_hotkey {
            for page in pages {
                offered.push((
                    trf("Window: show page {0}", &[&page]),
                    Deed::ShowPage { page },
                ));
            }
        }
        offered
    }

    pub(super) fn refresh_profiles_page(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let play = window.global::<Play>();
        let profiles = &self.play.profiles;
        let rows = profiles
            .profiles
            .iter()
            .enumerate()
            .map(|(index, profile)| {
                let colour = Colour::rgb(profile.colour_at(index));
                ProfileRow {
                    name: profile.name.as_str().into(),
                    colour: slint::Color::from_rgb_u8(colour.red(), colour.green(), colour.blue()),
                    icon: super::play::outline(&profile.icon).into(),
                }
            })
            .collect();
        sync(&self.play.profile_rows, rows);
        play.set_active_profile(i32::from(self.play.active_profile));
        play.set_profiles_automatic(profiles.automatic);
        let notice = self
            .play
            .profile_status
            .and_then(|status| status.notice(self.play.active_profile));
        play.set_profile_status(notice.unwrap_or_default().into());

        let names: Vec<String> = profiles
            .profiles
            .iter()
            .map(|profile| profile.name.clone())
            .collect();
        let name_choices: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut settings = Vec::new();
        let selected = self.selected_profile();
        if let Some(profile) = profiles.profiles.get(selected) {
            settings.push(heading_row(&tr("This Profile")));
            settings.push(text_row("name", &tr("Name"), &profile.name));
            settings.push(colour_row(
                "colour",
                &tr("Colour"),
                Colour::rgb(profile.colour_at(selected)),
            ));
            settings.push(icon_row("icon", &tr("Icon"), &profile.icon));
            settings.push(heading_row(&tr("When This Profile Is Loaded")));
            deed_rows(
                &mut settings,
                "",
                &profile.actions,
                &self.deeds_offered(false),
            );
            if selected >= GlobalProfiles::COUNT {
                settings.push(button_row("remove", &tr("Delete This Profile")));
            }
        }
        settings.push(heading_row(&tr("Settings")));
        if profiles.profiles.len() < GlobalProfiles::MOST {
            settings.push(button_row("add", &tr("Add a Profile")));
        }
        settings.push(switch_row(
            "tray",
            &tr("List the profiles in the tray menu"),
            profiles.tray,
        ));
        settings.push(picker_row(
            "default",
            &tr("Default profile"),
            &name_choices,
            usize::from(profiles.default_or_first()) - 1,
        ));
        settings.push(switch_row(
            "restore",
            &tr("Start with the profile last chosen by hand"),
            profiles.restore,
        ));
        settings.push(note_row(&tr(
            "The default profile is loaded when the service starts and, while the rules switch profiles, \
             whenever none of them holds, unless they are set to keep the active one. With the switch \
             above, the start loads the profile last chosen by hand instead; while the rules switch \
             profiles, they choose it from the start.",
        )));
        sync_props(&self.play.profile_settings, settings);

        let mut rules = vec![
            switch_row(
                "automatic",
                &tr("Let the rules switch profiles"),
                profiles.automatic,
            ),
            picker_row(
                "when-none",
                // i18n: the label of what the rules do when none of them holds
                &tr("When no rule holds"),
                &[
                    // i18n: a choice for "When no rule holds"
                    tr_static("Load the default profile"),
                    // i18n: a choice for "When no rule holds"
                    tr_static("Keep the active profile"),
                ],
                usize::from(profiles.when_none == WhenNone::Keep),
            ),
            note_row(&tr(
                "The first rule in the list whose conditions all hold decides which profile is loaded; when none \
                 does, the choice above decides. A green dot marks a rule that holds now, a red one a rule that \
                 does not, and no dot a rule that was not looked at.",
            )),
        ];
        for (index, rule) in profiles.rules.iter().enumerate() {
            let title = trf("Rule {0}", &[&(index + 1)]);
            rules.push(match self.play.rules_met.get(index).copied().flatten() {
                Some(holds) => marked_heading_row(&title, holds),
                None => heading_row(&title),
            });
            rules.push(picker_row(
                &format!("rule{index}-profile"),
                // i18n: the label of the profile a rule loads: "Loads: Gaming"
                &tr("Loads"),
                &name_choices,
                usize::from(rule.profile).saturating_sub(1),
            ));
            for (position, condition) in rule.conditions.iter().enumerate() {
                let key = |what: &str| format!("rule{index}-cond{position}-{what}");
                let kind = match condition {
                    RuleCondition::Compare { .. } => 0,
                    RuleCondition::Process { .. } => 1,
                    RuleCondition::Time { .. } => 2,
                    RuleCondition::Interval { .. } => 3,
                };
                rules.push(picker_row(
                    &key("kind"),
                    &trf("Condition {0}", &[&(position + 1)]),
                    &[
                        // i18n: a kind of condition: a value is compared with a number
                        tr_static("Compare"),
                        // i18n: a kind of condition: it holds while a program runs
                        tr_static("Program runs"),
                        // i18n: a kind of condition: it holds between two times of the day
                        tr_static("Time of day"),
                        // i18n: a kind of condition: it holds for a stretch of time, again and again
                        tr_static("Interval"),
                    ],
                    kind,
                ));
                match condition {
                    RuleCondition::Compare {
                        value,
                        test,
                        than,
                        to,
                        delay,
                        band,
                        release,
                    } => {
                        let signs: Vec<&str> =
                            Compare::ALL.iter().map(|test| test.sign()).collect();
                        let sign = Compare::ALL
                            .iter()
                            .position(|known| known == test)
                            .unwrap_or(0);
                        self.automation_source_rows(
                            &mut rules,
                            &key("value"),
                            &inner(&tr("Data source")),
                            value,
                        );
                        rules.push(picker_row(
                            &key("test"),
                            // i18n: the label of how a value is compared: greater, less, equal
                            &inner(&tr("Condition")),
                            &signs,
                            sign,
                        ));
                        if *test == Compare::Range {
                            for (what, label, number) in
                                [("than", tr("From"), *than), ("to", tr("To"), *to)]
                            {
                                rules.push(number_row(
                                    &key(what),
                                    &inner(&label),
                                    number,
                                    100,
                                    2,
                                    (-1.0e6, 1.0e6),
                                ));
                            }
                        } else {
                            rules.push(number_row(
                                &key("than"),
                                // i18n: the label of the number a value is compared with, under "Condition: >"
                                &inner(&tr("than")),
                                *than,
                                100,
                                2,
                                (-1.0e6, 1.0e6),
                            ));
                        }
                        rules.push(number_row(
                            &key("delay"),
                            // i18n: for how many seconds a comparison has to hold before it counts
                            &inner(&tr("Delay in s")),
                            f64::from(*delay),
                            1,
                            0,
                            (0.0, 86_400.0),
                        ));
                        if test.has_band() {
                            rules.push(number_row(
                                &key("band"),
                                // i18n: how far back past its limit a comparison that counts may go and still count
                                &inner(&tr("Hysteresis")),
                                *band,
                                100,
                                2,
                                (0.0, 1.0e6),
                            ));
                        }
                        rules.push(number_row(
                            &key("release"),
                            // i18n: for how many seconds a comparison still counts after it stopped holding
                            &inner(&tr("Release delay in s")),
                            f64::from(*release),
                            1,
                            0,
                            (0.0, 86_400.0),
                        ));
                        rules.push(note_row(if test.has_band() {
                            tr_static(
                                "The delay holds the comparison back until it has held that long. Once it \
                                 counts, it keeps counting while the value stays within the hysteresis past \
                                 the limit, and for the release delay after that.",
                            )
                        } else {
                            tr_static(
                                "The delay holds the comparison back until it has held that long. Once it \
                                 counts, it keeps counting for the release delay after it stops holding.",
                            )
                        }));
                    }
                    RuleCondition::Process { name, need } => {
                        rules.push(text_row(&key("name"), &inner(&tr("Programs")), name));
                        rules.push(picker_row(
                            &key("need"),
                            // i18n: the label of how many of the programs have to run: one, all or none
                            &inner(&tr("Holds when")),
                            &coldplate_ipc::ProcessNeed::ALL.map(coldplate_ipc::ProcessNeed::name),
                            coldplate_ipc::ProcessNeed::ALL
                                .iter()
                                .position(|each| each == need)
                                .unwrap_or(0),
                        ));
                        rules.push(note_row(&tr("Several programs are separated by commas.")));
                        if coldplate_ipc::sandbox::host_closed() {
                            rules.push(note_row(&tr(
                                "This Flatpak may not look outside its sandbox, so the rule sees only \
                                 Coldplate's own programs.",
                            )));
                        }
                    }
                    RuleCondition::Time { from, to, days } => {
                        rules.push(text_row(
                            &key("from"),
                            // i18n: the label of the time of day from which a condition holds
                            &inner(&tr("From")),
                            &clock_text(*from),
                        ));
                        rules.push(text_row(
                            &key("to"),
                            // i18n: the label of the time of day until which a condition holds
                            &inner(&tr("To")),
                            &clock_text(*to),
                        ));
                        rules.push(text_row(
                            &key("days"),
                            // i18n: the label of the days of the week a condition holds on: "On: Mon Tue Wed"
                            &inner(&tr("On")),
                            &days_text(*days),
                        ));
                        rules.push(note_row(&tr(
                            "Times are written as hours, minutes and seconds, such as 22:30:00. The condition \
                             holds from the first time up to the second; one that ends before it starts runs \
                             over midnight, one that ends where it starts holds all day. The day that counts \
                             is the one it is now, also after midnight.",
                        )));
                    }
                    RuleCondition::Interval {
                        total,
                        start,
                        active,
                    } => {
                        let times = [
                            (
                                "total",
                                // i18n: the length of one round of an interval condition
                                tr("Total time"),
                                *total,
                                &RuleCondition::INTERVAL_TOTALS[..],
                            ),
                            (
                                "start",
                                // i18n: how far into each round an interval condition starts to hold
                                tr("Starts after"),
                                *start,
                                &RuleCondition::INTERVAL_STARTS[..],
                            ),
                            (
                                "active",
                                // i18n: for how long an interval condition holds in each round
                                tr("Holds for"),
                                *active,
                                &RuleCondition::INTERVAL_ACTIVES[..],
                            ),
                        ];
                        for (what, label, seconds, presets) in times {
                            rules.push(text_row(
                                &key(what),
                                &inner(&label),
                                &coldplate_ipc::play::duration_text(u64::from(seconds)),
                            ));
                            rules.push(presets_row(
                                &key(&format!("{what}-preset")),
                                presets,
                                seconds,
                            ));
                        }
                        rules.push(note_row(&tr(
                            "In every round the condition holds from the start for the time given, at most \
                             until the round ends; then the next round begins. The rounds count from when the \
                             global profiles were last changed or the service started. Times are written \
                             in d, h, m and s, such as 1h 30m.",
                        )));
                    }
                }
                rules.push(button_row(&key("remove"), &tr("Remove This Condition")));
            }
            rules.push(button_row(
                &format!("rule{index}-add"),
                &tr("Add a Condition"),
            ));
            if index > 0 {
                rules.push(button_row(
                    &format!("rule{index}-up"),
                    &tr("Give This Rule a Higher Priority"),
                ));
            }
            rules.push(button_row(
                &format!("rule{index}-remove"),
                &tr("Remove This Rule"),
            ));
        }
        rules.push(heading_row(""));
        rules.push(button_row("rule-add", &tr("Add a Rule")));
        sync_props(&self.play.rule_settings, rules);
    }

    fn send_profiles(&mut self) {
        let profiles = self.play.profiles.clone();
        self.send(Request::SetGlobalProfiles { profiles }, Awaiting::Play);
        self.refresh_profiles_page();
    }

    pub(super) fn switch_global(&mut self, profile: i32) {
        if self.play.profiles.automatic {
            return;
        }
        if let Ok(profile) = u8::try_from(profile) {
            let again = profile == self.play.active_profile;
            self.send(
                Request::SwitchGlobalProfile { profile, again },
                Awaiting::Other,
            );
        }
    }

    pub(super) fn show_page_asked(&mut self, page: &str, desktop: bool) {
        if desktop {
            if let Some(put) = &self.desktop {
                put(Some(page.to_string()).filter(|page| !page.is_empty()));
            }
            return;
        }
        let Some(position) = self.page_names().iter().position(|name| name == page) else {
            return;
        };
        if let Some(window) = self.window.upgrade() {
            window.set_page(crate::Page::Overview);
        }
        self.show_page(position as i32);
    }

    pub(super) fn device_name(&self) -> String {
        self.device
            .as_ref()
            .map(|device| device.name.clone())
            .or_else(|| {
                self.seen
                    .iter()
                    .find(|seen| seen.supported)
                    .map(|seen| seen.name.clone())
            })
            .filter(|name| !name.is_empty())
            .or_else(|| Some(self.play.ui.known_device.clone()))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "OCTO".to_string())
    }

    pub fn open_other_device_when_seen(&mut self, place: usize, view: crate::DeviceView) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        self.other_page_waits = Some((window.get_page(), place, view));
        self.refresh_device_names();
    }

    pub(super) fn refresh_device_names(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<crate::App>();
        app.set_device_name(self.device_name().into());
        let previous = app.get_other_devices();
        let selected = previous.row_data(app.get_other_selected() as usize);
        let mut others: Vec<crate::OtherDevice> = self
            .seen
            .iter()
            .filter(|seen| !seen.supported)
            .map(|seen| {
                let source = coldplate_engine::readings::Source::of(seen.product, &seen.serial);
                let copies = self.seen.iter().filter(|device| device.product == seen.product).count();
                let identity = device_key(seen);
                let aquaero = seen.product == coldplate_proto::aquaero::USB_PRODUCT_ID;
                let status = seen.aquaero.or(seen.aquaero_monitor).filter(|_| aquaero);
                let family = devices::legacy(seen.product, &seen.name)
                    .filter(|_| !seen.kind.is_empty() || devices::lookup(seen.product).is_some());
                let mut name = if aquaero {
                    status.and_then(|s| coldplate_proto::aquaero::Model::from_hardware(s.hardware))
                        .map_or("aquaero", |model| model.name()).to_owned()
                } else if let Some(model) = family && seen.usb_port.is_empty() {
                    if seen.name == trf("Device {0}", &[&format!("{:04x}", seen.product)]) {
                        model.name.to_owned()
                    } else {
                        devices::shown_name(seen.product, &seen.name)
                    }
                } else {
                    seen.name.clone()
                };
                if aquaero && copies > 1 && !seen.serial.is_empty() {
                    name = coldplate_engine::readings::Source::aquaero_usb(&seen.serial, &name).name;
                }
                let mut prefix = String::new();
                let mut location = String::new();
                if let Some(mut source) = source {
                    if seen.product == coldplate_proto::quadro::USB_PRODUCT_ID && copies > 1 {
                        name.clone_from(&source.name);
                    }
                    prefix = format!("host/{}", source.prefix);
                    if aquaero && self.aquaero_readings(&seen.serial, &prefix).iter()
                        .any(|(_, info)| info.id.starts_with("host/aquaero/")) {
                        source.folder = coldplate_engine::aquaero::folder_name();
                    }
                    let place = |folder: &str| format!("{} › {folder}", tr("This computer"));
                    // i18n: below a device's readings; {0} and {1} are places in the list of values
                    location = trf(
                        "These values are listed under \"{0}\". The kernel driver's values of this device, if it gives any, are listed under \"{1}\".",
                        &[&place(&source.folder), &place(&tr("Mainboard"))],
                    );
                } else if let Some(sensors) = &seen.hwmon {
                    if !sensors.chip.is_empty() {
                        prefix = format!("host/{}/", sensors.chip);
                    }
                    if copies > 1 && seen.usb_port.is_empty() {
                        let code = match coldplate_engine::host::chip_code(&sensors.chip) {
                            Some((_, code)) => code.to_owned(),
                            None if !sensors.port.is_empty() => sensors.port.clone(),
                            None => format!("{:08x}", coldplate_ipc::short_hash(if seen.serial.is_empty() { &identity } else { &seen.serial })),
                        };
                        name = match seen.product {
                            coldplate_proto::aquastream::USB_PRODUCT_ID => format!("ULTIMATE {code}"),
                            coldplate_proto::aquastream_xt::USB_PRODUCT_ID => format!("XT {code}"),
                            _ => format!("{name} {code}"),
                        };
                    }
                    // i18n: {0} is the path to a folder of sensor readings
                    location = trf(
                        "Linux supplies these readings. Find them under “{0}” to add them to a page, a log or an automation.",
                        &[&format!("{} › {}", tr("This computer"), tr("Mainboard"))],
                    );
                }
                let usb_id = format!("0c70:{:04x}", seen.product);
                crate::OtherDevice {
                    aquaero,
                    aquaero_monitor: seen.aquaero_monitor.is_some(),
                    aquaero_read_only: seen.aquaero_monitor.is_some() && seen.aquaero_read_only,
                    firmware: status.map(|s| s.firmware.to_string()).unwrap_or_default().into(),
                    hardware: status.map(|s| s.hardware.to_string()).unwrap_or_default().into(),
                    structure: status.map(|s| s.structure.to_string()).unwrap_or_default().into(),
                    expanded: previous.iter().any(|d| d.expanded && d.usb_id == usb_id && d.identity == identity),
                    d5next: seen.product == coldplate_proto::d5next::USB_PRODUCT_ID,
                    aquastream: matches!(seen.product, coldplate_proto::aquastream::USB_PRODUCT_ID | coldplate_proto::aquastream_xt::USB_PRODUCT_ID),
                    xt: seen.product == coldplate_proto::aquastream_xt::USB_PRODUCT_ID,
                    flow_meter: seen.product == coldplate_proto::highflow_usb::USB_PRODUCT_ID
                        && coldplate_proto::highflow_usb::is_flow_meter(&seen.name),
                    ampinel: seen.product == coldplate_proto::ampinel::USB_PRODUCT_ID,
                    poweradjust: seen.product == coldplate_proto::poweradjust3::USB_PRODUCT_ID,
                    leakshield: seen.product == coldplate_proto::leakshield::USB_PRODUCT_ID,
                    usb_problem: seen.hwmon.as_ref().map(|linux| linux.usb_problem.as_str()).unwrap_or_default().into(),
                    quadro: seen.product == coldplate_proto::quadro::USB_PRODUCT_ID,
                    farbwerk_usb: seen.product == coldplate_proto::farbwerk_usb::USB_PRODUCT_ID,
                    farbwerk: seen.product == coldplate_proto::farbwerk360::USB_PRODUCT_ID,
                    highflow: seen.product == coldplate_proto::highflow::USB_PRODUCT_ID,
                    hwmon: seen.hwmon.is_some(),
                    identity: identity.into(),
                    name: name.into(),
                    kind: family.map_or_else(|| seen.kind.clone(), |model| tr(model.kind)).into(),
                    usb_family: family.map_or("", |model| model.name).into(),
                    usb_port: seen.usb_port.as_str().into(),
                    usb_id: usb_id.into(),
                    serial: seen.serial.as_str().into(),
                    kernel_driver: seen.kernel_driver,
                    unreachable: seen.unreachable,
                    note: other_note(seen).into(),
                    prefix: prefix.into(),
                    location: location.into(),
                    reading: seen.reading_problem().into(),
                }
            })
            .collect();
        if window.get_page() == crate::Page::OtherDevice
            && let Some(selected) = selected
        {
            if let Some(place) = others.iter().position(|device| {
                device.usb_id == selected.usb_id && device.identity == selected.identity
            }) {
                app.set_other_selected(place as i32);
            } else {
                app.set_other_selected(0);
                window.set_page(crate::Page::Overview);
            }
        }
        if let Some((page, place, view)) = self.other_page_waits
            && let Some(device) = others.get_mut(place)
        {
            self.other_page_waits = None;
            if page == window.get_page() {
                app.set_other_selected(place as i32);
                device.expanded = device.hwmon || !device.prefix.is_empty() || device.farbwerk;
                app.set_other_view(if view == crate::DeviceView::Rgb {
                    if device.farbwerk_usb && device.expanded {
                        view
                    } else {
                        crate::DeviceView::Details
                    }
                } else if device.d5next
                    && device.expanded
                    && matches!(
                        view,
                        crate::DeviceView::Pump
                            | crate::DeviceView::Rgbpx
                            | crate::DeviceView::Fans
                            | crate::DeviceView::Alarms
                    )
                {
                    view
                } else if view == crate::DeviceView::Pump
                    || (view == crate::DeviceView::Controllers && !device.aquaero)
                {
                    crate::DeviceView::Details
                } else if device.farbwerk {
                    match view {
                        crate::DeviceView::Rgbpx => view,
                        crate::DeviceView::Fans | crate::DeviceView::Sensors => {
                            crate::DeviceView::Sensors
                        }
                        _ => crate::DeviceView::Details,
                    }
                } else if matches!(
                    view,
                    crate::DeviceView::Display
                        | crate::DeviceView::Alarms
                        | crate::DeviceView::Standby
                        | crate::DeviceView::Aquabus
                        | crate::DeviceView::UsbCurrent
                ) || (matches!(view, crate::DeviceView::Rgbpx | crate::DeviceView::Names)
                    && device.highflow)
                {
                    if device.expanded
                        && (device.highflow
                            || (device.quadro && view == crate::DeviceView::Aquabus))
                    {
                        view
                    } else {
                        crate::DeviceView::Details
                    }
                } else if device.hwmon
                    && matches!(view, crate::DeviceView::Fans | crate::DeviceView::Sensors)
                {
                    crate::DeviceView::Sensors
                } else if device.expanded
                    && !device.hwmon
                    && (!matches!(view, crate::DeviceView::Names | crate::DeviceView::Rgbpx)
                        || device.quadro)
                {
                    view
                } else {
                    crate::DeviceView::Details
                });
                window.set_page(crate::Page::OtherDevice);
            }
        }
        if app.get_other_selected() >= others.len() as i32 {
            app.set_other_selected(0);
            if window.get_page() == crate::Page::OtherDevice {
                window.set_page(crate::Page::Overview);
            }
        }
        app.set_other_devices(slint::ModelRc::from(std::rc::Rc::new(
            slint::VecModel::from(others),
        )));
        self.refresh_other_readings();
        app.set_probe_command(
            match packaging() {
                (true, _) => format!("flatpak run --command=coldplatectl {APP_ID} probe"),
                _ => "coldplatectl probe".to_string(),
            }
            .into(),
        );
        self.refresh_device_order();
    }

    pub(super) fn refresh_other_readings(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if window.get_page() != crate::Page::OtherDevice {
            self.leak = None;
            self.clear_quadro();
            self.clear_aquaero();
            self.clear_d5();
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
        let device = self
            .seen
            .iter()
            .filter(|d| !d.supported)
            .nth(app.get_other_selected() as usize);
        app.set_can_add_linux_page(device.is_some_and(|d| self.can_add_linux_page(d)));
        app.set_can_add_aquaero_page(device.is_some_and(|d| self.can_add_aquaero_page(d)));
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
        self.show_quadro_feed(&app);
        let mut rows = Vec::new();
        let mut fans = BTreeMap::<usize, crate::FanReadings>::new();
        let mut aux = Vec::new();
        let mut live = [false; coldplate_proto::aquaero::OUTPUT_COUNT];
        app.set_monitor_boards(self.play.service.monitor.boards);
        if let Some(device) = selected.as_ref().filter(|device| device.hwmon) {
            if self.play.service.monitor.boards && !device.prefix.is_empty() {
                rows = self.kernel_readings(&device.prefix);
            }
        } else if let Some(device) = selected
            .as_ref()
            .filter(|device| !device.prefix.is_empty() && device.reading.is_empty())
        {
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
                if device.quadro && slot.starts_with("soft") && self.reading_raw(&info.id).is_none()
                {
                    continue;
                }
                let reading = self.reading(&info.id);
                let value = self.value_text(info, reading).into();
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
                    let row = fans.entry(number).or_insert_with(|| {
                        // i18n: a row on a controller's page; {0} is the number of the fan
                        let label = trf("Fan {0}", &[&number]);
                        crate::FanReadings {
                            number: number as i32,
                            name: self.channel_label(&format!("fan{number}"), &label).into(),
                            ..Default::default()
                        }
                    });
                    match part {
                        "speed" => {
                            if device.aquaero && (1..=live.len()).contains(&number) {
                                live[number - 1] = reading.is_some();
                            }
                            row.speed = value;
                            row.speed_scale = self.speed_display(&info.id, info.scale as i32);
                        }
                        "controller" => row.controller = value,
                        "output" => row.output = value,
                        "voltage" => row.voltage = value,
                        "current" => row.current = value,
                        "power" => row.power = value,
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
                    rows.push(crate::DeviceReading {
                        heading: heading.into(),
                        name: if device.quadro {
                            self.channel_label(slot, &info.name)
                        } else {
                            info.name.clone()
                        }
                        .into(),
                        value,
                        missing: reading.is_none(),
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
                            "Live readings · {0} · {1} · {2} · {3} · {4}",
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
        sync(&self.models.aquaero_aux, aux);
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

    fn other_keys(&self) -> Vec<String> {
        self.seen
            .iter()
            .filter(|seen| !seen.supported)
            .map(device_key)
            .collect()
    }

    pub(super) fn refresh_device_order(&mut self) {
        let places = device_places(&self.play.ui.device_order, &self.other_keys());
        if let Some(window) = self.window.upgrade() {
            window
                .global::<crate::App>()
                .set_device_places(slint::ModelRc::from(std::rc::Rc::new(
                    slint::VecModel::from(places),
                )));
        }
    }

    pub(super) fn move_device(&mut self, place: i32, by: i32) {
        let others = self.other_keys();
        let mut places = device_places(&self.play.ui.device_order, &others);
        let Some(from) = usize::try_from(place)
            .ok()
            .filter(|from| *from < places.len())
        else {
            return;
        };
        let Some(to) = from
            .checked_add_signed(by as isize)
            .filter(|to| *to < places.len())
        else {
            return;
        };
        places.swap(from, to);
        let shown: Vec<String> = places
            .iter()
            .map(|&place| match usize::try_from(place) {
                Ok(other) => others[other].clone(),
                Err(_) => OWN_DEVICE.to_string(),
            })
            .collect();
        let absent: Vec<String> = self
            .play
            .ui
            .device_order
            .iter()
            .filter(|key| !shown.contains(key))
            .cloned()
            .collect();
        self.play.ui.device_order = shown.into_iter().chain(absent).collect();
        self.save_ui();
        self.refresh_device_order();
    }

    pub fn set_changes_desktop(&mut self) {
        self.changes_desktop = true;
        if std::env::var_os("FLATPAK_ID").is_none() && icon::desktop_finish() != self.play.ui.icon {
            let _ = icon::set_desktop_finish(self.play.ui.icon);
        }
    }

    pub fn set_desktop(&mut self, put: Box<dyn Fn(Option<String>)>) {
        self.desktop = Some(put);
    }

    pub(super) fn set_profile_setting(&mut self, key: &str, text: &str) {
        let selected = self.selected_profile();
        let choice = text.trim().parse::<usize>().ok();
        let offered = self.deeds_offered(false);
        let profiles = &mut self.play.profiles;
        let count = profiles.profiles.len();
        match key {
            "tray" => profiles.tray = text == "1",
            "restore" => profiles.restore = text == "1",
            "default" => {
                let Some(choice) = choice.filter(|choice| *choice < count) else {
                    return;
                };
                profiles.default_profile = choice as u8 + 1;
            }
            "add" => {
                if count >= GlobalProfiles::MOST {
                    return;
                }
                profiles.profiles.push(GlobalProfile {
                    // i18n: the name a new global profile starts with
                    name: trf("Profile {0}", &[&(count + 1)]),
                    colour: None,
                    actions: Vec::new(),
                    icon: String::new(),
                });
                if let Some(window) = self.window.upgrade() {
                    window.global::<Play>().set_selected_profile(count as i32);
                }
            }
            "remove" => {
                if selected < GlobalProfiles::COUNT {
                    return;
                }
                if let Some(window) = self.window.upgrade() {
                    window
                        .global::<Play>()
                        .set_selected_profile(selected as i32 - 1);
                }
                self.send(
                    Request::RemoveGlobalProfile {
                        profile: selected as u8 + 1,
                    },
                    Awaiting::Play,
                );
                return;
            }
            _ => {
                let Some(profile) = profiles.profiles.get_mut(selected) else {
                    return;
                };
                match key {
                    "name" => {
                        let name: String = text.trim().chars().take(40).collect();
                        if name.is_empty() {
                            return;
                        }
                        profile.name = name;
                    }
                    "icon" => {
                        let Some(icon) = icon_chosen(text) else {
                            return;
                        };
                        profile.icon = icon;
                    }
                    "colour" => {
                        let Some(colour) = Colour::parse(text) else {
                            return;
                        };
                        profile.colour = Some(
                            u32::from(colour.red()) << 16
                                | u32::from(colour.green()) << 8
                                | u32::from(colour.blue()),
                        );
                    }
                    _ => {
                        if !change_deeds(&mut profile.actions, key, choice, &offered) {
                            return;
                        }
                    }
                }
            }
        }
        self.send_profiles();
    }

    pub(super) fn set_rule_setting(&mut self, key: &str, text: &str) {
        let number = text.trim().parse::<f64>().ok();
        let choice = text.trim().parse::<usize>().ok();
        let profile_count = self.play.profiles.profiles.len();
        let rules = &mut self.play.profiles.rules;
        if key == "automatic" {
            self.play.profiles.automatic = text == "1";
            self.send_profiles();
            return;
        }
        if key == "when-none" {
            self.play.profiles.when_none = if choice == Some(1) {
                WhenNone::Keep
            } else {
                WhenNone::Default
            };
            self.send_profiles();
            return;
        }
        if key == "rule-add" {
            rules.push(AutoRule {
                profile: 1,
                conditions: vec![RuleCondition::Process {
                    name: String::new(),
                    need: coldplate_ipc::ProcessNeed::One,
                }],
            });
            self.send_profiles();
            return;
        }
        let Some((index, rest)) = key
            .strip_prefix("rule")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(index, rest)| Some((index.parse::<usize>().ok()?, rest)))
        else {
            return;
        };
        if index >= rules.len() {
            return;
        }
        let mut unread = false;
        match rest {
            "profile" => {
                rules[index].profile = choice.map_or(rules[index].profile, |choice| {
                    (choice + 1).clamp(1, profile_count) as u8
                })
            }
            "add" => rules[index].conditions.push(RuleCondition::Process {
                name: String::new(),
                need: coldplate_ipc::ProcessNeed::One,
            }),
            "up" => {
                if index > 0 {
                    rules.swap(index, index - 1);
                }
            }
            "remove" => {
                rules.remove(index);
            }
            _ => {
                let Some((position, what)) = rest
                    .strip_prefix("cond")
                    .and_then(|rest| rest.split_once('-'))
                    .and_then(|(position, what)| Some((position.parse::<usize>().ok()?, what)))
                else {
                    return;
                };
                let conditions = &mut rules[index].conditions;
                if position >= conditions.len() {
                    return;
                }
                if what == "remove" {
                    conditions.remove(position);
                } else if what == "value" {
                    self.play.picking = Some(Pick::Condition(index, position));
                    if let Some(window) = self.window.upgrade() {
                        window.global::<Play>().set_picking(true);
                    }
                    return;
                } else if what == "kind" {
                    let same = matches!(
                        (&conditions[position], choice),
                        (RuleCondition::Compare { .. }, Some(0))
                            | (RuleCondition::Process { .. }, Some(1))
                            | (RuleCondition::Time { .. }, Some(2))
                            | (RuleCondition::Interval { .. }, Some(3))
                    );
                    if !same {
                        conditions[position] = match choice {
                            Some(0) => RuleCondition::Compare {
                                value: String::new(),
                                test: Compare::Greater,
                                than: 0.0,
                                to: 0.0,
                                delay: 0,
                                band: 0.0,
                                release: 0,
                            },
                            Some(2) => RuleCondition::Time {
                                from: 0,
                                to: 0,
                                days: 0b111_1111,
                            },
                            Some(3) => RuleCondition::Interval {
                                total: 60,
                                start: 0,
                                active: 30,
                            },
                            _ => RuleCondition::Process {
                                name: String::new(),
                                need: coldplate_ipc::ProcessNeed::One,
                            },
                        };
                    }
                } else {
                    match (&mut conditions[position], what) {
                        (RuleCondition::Compare { test, .. }, "test") => {
                            *test = choice
                                .and_then(|choice| Compare::ALL.get(choice).copied())
                                .unwrap_or(*test);
                        }
                        (RuleCondition::Compare { than, .. }, "than") => {
                            *than = number.map_or(*than, |v| v / 100.0)
                        }
                        (RuleCondition::Compare { to, .. }, "to") => {
                            *to = number.map_or(*to, |v| v / 100.0)
                        }
                        (RuleCondition::Compare { delay, .. }, "delay") => {
                            *delay = number
                                .map_or(*delay, |seconds| seconds.clamp(0.0, 86_400.0) as u32);
                        }
                        (RuleCondition::Compare { band, .. }, "band") => {
                            *band = number.map_or(*band, |v| (v / 100.0).clamp(0.0, 1.0e6));
                        }
                        (RuleCondition::Compare { release, .. }, "release") => {
                            *release = number
                                .map_or(*release, |seconds| seconds.clamp(0.0, 86_400.0) as u32);
                        }
                        (RuleCondition::Process { name, .. }, "name") => {
                            *name = text.trim().chars().take(200).collect()
                        }
                        (RuleCondition::Process { need, .. }, "need") => {
                            *need = choice
                                .and_then(|choice| {
                                    coldplate_ipc::ProcessNeed::ALL.get(choice).copied()
                                })
                                .unwrap_or(*need);
                        }
                        (RuleCondition::Time { from, .. }, "from") => {
                            match seconds_of(text).filter(|seconds| *seconds < RuleCondition::DAY) {
                                Some(seconds) => *from = seconds,
                                None => unread = true,
                            }
                        }
                        (RuleCondition::Time { to, .. }, "to") => match seconds_of(text) {
                            Some(seconds) => *to = seconds,
                            None => unread = true,
                        },
                        (
                            RuleCondition::Interval {
                                total,
                                start,
                                active,
                            },
                            what,
                        ) if what.starts_with("total")
                            || what.starts_with("start")
                            || what.starts_with("active") =>
                        {
                            let (seconds, presets) = match what.split('-').next() {
                                Some("total") => (total, &RuleCondition::INTERVAL_TOTALS[..]),
                                Some("start") => (start, &RuleCondition::INTERVAL_STARTS[..]),
                                _ => (active, &RuleCondition::INTERVAL_ACTIVES[..]),
                            };
                            let chosen = if what.ends_with("-preset") {
                                choice.and_then(|choice| presets.get(choice).copied())
                            } else {
                                coldplate_ipc::play::duration_of(text)
                                    .and_then(|typed| u32::try_from(typed).ok())
                            };
                            match chosen {
                                Some(chosen) => {
                                    *seconds = chosen.min(RuleCondition::LONGEST_INTERVAL)
                                }
                                None => unread = true,
                            }
                        }
                        (RuleCondition::Time { days, .. }, "days") => {
                            let read = days_of(text);
                            if read != 0 {
                                *days = read;
                            }
                        }
                        _ => return,
                    }
                }
            }
        }
        if unread {
            self.refresh_profiles_page();
            return;
        }
        self.send_profiles();
    }

    pub(super) fn condition_value_picked(&mut self, rule: usize, condition: usize, value: &str) {
        if let Some(RuleCondition::Compare { value: watched, .. }) = self
            .play
            .profiles
            .rules
            .get_mut(rule)
            .and_then(|rule| rule.conditions.get_mut(condition))
        {
            *watched = value.to_string();
            self.send_profiles();
        }
    }

    pub(super) fn refresh_hotkeys(&mut self) {
        let own = own_command();
        let offered = self.deeds_offered(true);
        let keys = hotkey_keys();
        let mut rows = vec![note_row(&tr(
            "A hotkey does things from anywhere: it loads a global profile, runs the action of an input value \
             or puts an overview page on the desktop. On Linux the desktop owns the keyboard: Coldplate asks it for \
             these key combinations, the desktop asks you to confirm them, and from then on they are the \
             desktop's. Which keys they are on can be changed in its shortcut settings, where they are listed \
             under Coldplate.",
        ))];
        for (index, hotkey) in self.play.hotkeys.iter().enumerate() {
            let key = |what: &str| format!("hotkey{index}-{what}");
            let (held, on) = hotkey.parts();
            rows.push(heading_row(&if hotkey.keys.is_empty() {
                // i18n: {0} is the name of a hotkey that is on no keys yet
                trf("{0} (No Keys)", &[&hotkey.name])
            } else {
                format!("{} ({})", hotkey.name, hotkey.keys)
            }));
            if hotkey.loads_device_profile() {
                let saved = self.play.hotkey_saved(index);
                direct_hotkey_rows(&mut rows, index, hotkey, &offered, saved);
                continue;
            }
            rows.push(text_row(&key("name"), &tr("Name"), &hotkey.name));
            let modifiers = [
                // i18n: a key held with another key, as a keyboard names it
                tr_static("Super (Windows key)"),
                // i18n: a key held with another key, as a keyboard names it
                tr_static("Alt"),
                // i18n: a key held with another key, as a keyboard names it
                tr_static("Shift"),
                // i18n: a key held with another key, as a keyboard names it
                tr_static("Ctrl"),
            ];
            for (modifier, name) in modifiers.iter().enumerate() {
                rows.push(switch_row(
                    &key(&format!("mod{modifier}")),
                    name,
                    held[modifier],
                ));
            }
            let mut among: Vec<&str> = keys.iter().map(String::as_str).collect();
            if !on.is_empty() && !among.contains(&on.as_str()) {
                among.push(&on);
            }
            let chosen = among
                .iter()
                .position(|known| *known == on)
                .unwrap_or(usize::MAX);
            // i18n: a key of the keyboard
            rows.push(picker_row(&key("key"), &tr("Key"), &among, chosen));
            deed_rows(
                &mut rows,
                &format!("hotkey{index}-"),
                &hotkey.actions,
                &offered,
            );
            let mut test = button_row(&key("test"), &tr("Test: Do What This Hotkey Does"));
            test.refuse = !self.play.hotkey_saved(index);
            rows.push(test);
            rows.push(button_row(&key("remove"), &tr("Remove This Hotkey")));
        }
        rows.push(heading_row(""));
        rows.push(button_row("hotkey-add", &tr("Add a Hotkey")));
        if !self.play.hotkeys.is_empty() {
            rows.push(button_row(
                "hotkey-bind",
                &tr("Ask the Desktop for These Keys"),
            ));
            rows.push(note_row(&if self.play.hotkeys_bound {
                tr("The desktop has taken these hotkeys. After changing the list, ask it again.")
            } else {
                tr(
                    "The desktop has not taken these hotkeys yet. Press the button and confirm what the desktop \
                     shows. Where a desktop offers programs no way to ask, bind the keys yourself in its shortcut \
                     settings to the commands below.",
                )
            }));
        }
        rows.push(heading_row(&tr("Binding Keys by Hand")));
        // i18n: {0} is the command that starts Coldplate; what follows it on its line stays as it is, but for NAME
        rows.push(note_row(&trf(
            "Any desktop can run a command on a key combination. This one does what the hotkey of that name \
             does:\n{0} --hotkey \"NAME\"\nand this one makes global profile 1 the active one:\n\
             {0} --switch-profile 1",
            &[&own],
        )));
        sync_props(&self.play.hotkey_settings, rows);
        if let Some(window) = self.window.upgrade() {
            window
                .global::<Play>()
                .set_switch_command(format!("{own} --switch-profile").into());
        }
    }

    pub(super) fn set_hotkey_setting(&mut self, key: &str, text: &str) {
        if key == "hotkey-bind" {
            self.send(Request::BindHotkeys, Awaiting::Other);
            return;
        }
        let offered = self.deeds_offered(true);
        let hotkeys = &mut self.play.hotkeys;
        let before = hotkeys.clone();
        if key == "hotkey-add" {
            hotkeys.push(new_hotkey(hotkeys));
        } else {
            let Some((index, what)) = key
                .strip_prefix("hotkey")
                .and_then(|rest| rest.split_once('-'))
                .and_then(|(index, what)| Some((index.parse::<usize>().ok()?, what)))
            else {
                return;
            };
            let Some(hotkey) = hotkeys.get_mut(index) else {
                return;
            };
            let direct = hotkey.loads_device_profile();
            if direct && !matches!(what, "test" | "remove" | "direct") {
                return;
            }
            let (mut held, mut on) = hotkey.parts();
            match what {
                "name" => {
                    let name: String = text.trim().chars().take(40).collect();
                    if name.is_empty() {
                        return;
                    }
                    hotkey.name = name;
                }
                "key" => {
                    let keys = hotkey_keys();
                    let Some(chosen) = text
                        .trim()
                        .parse::<usize>()
                        .ok()
                        .and_then(|choice| keys.get(choice))
                    else {
                        return;
                    };
                    on.clone_from(chosen);
                    hotkey.keys = Hotkey::keys_of(held, &on);
                }
                "test" => {
                    let name = hotkey.name.clone();
                    let hotkey = if hotkey.id.is_empty() {
                        name
                    } else {
                        hotkey.id.clone()
                    };
                    self.send(Request::PressHotkey { hotkey }, Awaiting::Other);
                    return;
                }
                "remove" => {
                    hotkeys.remove(index);
                }
                "direct" if direct => {
                    hotkey
                        .actions
                        .retain(|deed| !matches!(deed, Deed::DeviceProfile { .. }));
                }
                _ => {
                    if let Some(modifier) = what
                        .strip_prefix("mod")
                        .and_then(|modifier| modifier.parse::<usize>().ok())
                        .filter(|modifier| *modifier < held.len())
                    {
                        held[modifier] = text == "1";
                        hotkey.keys = Hotkey::keys_of(held, &on);
                    } else if !change_deeds(
                        &mut hotkey.actions,
                        what,
                        text.trim().parse::<usize>().ok(),
                        &offered,
                    ) {
                        return;
                    }
                }
            }
        }
        coldplate_engine::hotkeys::renew_ids(hotkeys, &before);
        let hotkeys = hotkeys.clone();
        self.send(Request::SetHotkeys { hotkeys }, Awaiting::Play);
        self.refresh_hotkeys();
    }

    pub fn desktop_page(&self) -> Option<String> {
        Some(self.play.ui.desktop_page.clone()).filter(|page| !page.is_empty())
    }

    pub fn set_desktop_page(&mut self, page: Option<&str>) {
        let page = page.unwrap_or_default();
        if self.play.ui.desktop_page != page {
            self.play.ui.desktop_page = page.to_string();
            self.save_ui();
        }
        self.refresh_desktop_mark();
    }

    pub(super) fn refresh_desktop_mark(&mut self) {
        let index = self
            .desktop_page()
            .and_then(|page| self.page_names().iter().position(|name| *name == page))
            .map_or(-1, |index| index as i32);
        if let Some(window) = self.window.upgrade() {
            window.global::<Pages>().set_desktop_page(index);
        }
    }

    pub fn set_login_portal(&mut self, ask: Box<dyn Fn(bool)>) {
        self.login_portal = Some(ask);
    }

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

    pub fn tray_arrived(&mut self, shown: bool) {
        self.tray_missing = !shown;
        self.refresh_app_settings();
        let note = if shown || self.play.ui.tray_note_seen {
            String::new()
        } else {
            tray_note()
        };
        if let Some(window) = self.window.upgrade()
            && !window.get_desktop_mode()
        {
            window.global::<crate::App>().set_tray_note(note.into());
        }
    }

    pub(super) fn tray_note_dismissed(&mut self) {
        self.play.ui.tray_note_seen = true;
        self.save_ui();
        if let Some(window) = self.window.upgrade() {
            window.global::<crate::App>().set_tray_note("".into());
        }
    }

    pub(super) fn open_project_page(&mut self) {
        self.star_ask_ended();
        let Some(window) = self.window.upgrade() else {
            return;
        };
        window.global::<crate::App>().set_unopened_page("".into());
        let weak = window.as_weak();
        crate::update::open_or(env!("CARGO_PKG_REPOSITORY"), move || {
            let _ = weak.upgrade_in_event_loop(|window| {
                window
                    .global::<crate::App>()
                    .set_unopened_page(env!("CARGO_PKG_REPOSITORY").into());
                window.set_page(crate::Page::Help);
            });
        });
    }

    pub fn set_installation(&mut self, installation: &Installation) {
        self.events_folder.clone_from(&installation.events);
        self.exports_folder.clone_from(&installation.exports);
        self.own_screenshots
            .clone_from(&installation.own_screenshots);
        self.login_folder.clone_from(&installation.login);
        let folder = |text: &str| Some(PathBuf::from(text)).filter(|path| path.is_absolute());
        self.config_folder = folder(&installation.config);
        self.data_folder = folder(&installation.data);
        self.screenshot_folder = Some(PathBuf::from(&self.play.ui.screenshot_folder))
            .filter(|folder| crate::screenshot::sandboxed() && folder.is_absolute())
            .or_else(|| installation.screenshots.clone());
        if let Some(window) = self.window.upgrade() {
            let play = window.global::<Play>();
            play.set_screenshot_folder_choosable(crate::screenshot::sandboxed());
            play.set_renderer(installation.renderer.as_str().into());
            play.set_config_folder(installation.config.as_str().into());
            play.set_data_folder(installation.data.as_str().into());
            play.set_kept_folder(
                self.kept_folder()
                    .map(|folder| folder.display().to_string())
                    .unwrap_or_default()
                    .into(),
            );
            let closed = Folders::shared_root().filter(|folder| {
                Folders::place() == Place::Own
                    && self.config_folder.is_some()
                    && !coldplate_ipc::sandbox::folder_open(folder)
            });
            play.set_folder_note(match closed {
                // i18n: {0} is a folder, {1} a command for a terminal
                Some(folder) => trf(
                    "This Flatpak may not reach {0}, so it keeps its own settings. To use the same settings as the AppImage, run this in a terminal and start Coldplate again: {1}",
                    &[
                        &folder.display(),
                        &coldplate_ipc::sandbox::allow_folder(&folder),
                    ],
                )
                .into(),
                None => slint::SharedString::new(),
            });
            let possible = self.login_portal.is_some()
                || self
                    .login_folder
                    .as_ref()
                    .is_some_and(|folder| fs::create_dir_all(folder).is_ok());
            play.set_autostart_possible(possible);
            play.set_autostart(self.starts_at_login(false));
            play.set_screenshot_folder(
                self.screenshot_folder
                    .as_deref()
                    .map(|folder| crate::screenshot::shown(folder).display().to_string())
                    .unwrap_or_default()
                    .into(),
            );
            window.global::<crate::App>().set_has_screenshots(
                self.screenshot_folder
                    .as_ref()
                    .is_some_and(|folder| folder.is_dir()),
            );
        }
        self.refresh_app_settings();
        self.refresh_hotkeys();
    }

    fn login_file(&self, window: bool) -> Option<PathBuf> {
        let folder = self.login_folder.as_ref()?;
        Some(if window {
            app_autostart_file(folder)
        } else {
            autostart_file(folder)
        })
    }

    fn starts_at_login(&self, window: bool) -> bool {
        match (&self.login_portal, window) {
            (Some(_), false) => self.play.ui.login_service,
            (Some(_), true) => self.play.ui.login_window,
            (None, _) => self.login_file(window).is_some_and(|file| file.exists()),
        }
    }

    pub fn follow_login(&mut self) {
        let own = if self.login_portal.is_some() {
            "portal"
        } else {
            "files"
        };
        let by = std::mem::replace(&mut self.play.ui.login_by, own.to_string());
        let before = (self.play.ui.login_service, self.play.ui.login_window);
        let moved = !by.is_empty() && by != own;
        if let Some(ask) = &self.login_portal {
            if moved {
                ask(before.0 || before.1);
            }
        } else if self.login_folder.is_some() {
            let delay = self.play.ui.start_delay;
            let entries = [
                (false, before.0.then(autostart_entry)),
                (true, before.1.then(|| app_autostart_entry(delay))),
            ];
            for (window, entry) in entries {
                if let (true, Some(file), Some(entry)) = (moved, self.login_file(window), entry)
                    && let Err(error) = set_login_file(&file, Some(entry))
                {
                    self.problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
                }
            }
            self.play.ui.login_service = self.starts_at_login(false);
            self.play.ui.login_window = self.starts_at_login(true);
        }
        let ui = &self.play.ui;
        if by != own || before != (ui.login_service, ui.login_window) {
            self.save_ui();
        }
        if let Some(window) = self.window.upgrade() {
            window
                .global::<Play>()
                .set_autostart(self.starts_at_login(false));
        }
        self.refresh_app_settings();
    }

    fn choose_login(&mut self, window: bool, enabled: bool) {
        let ui = &mut self.play.ui;
        let before = ui.login_service || ui.login_window;
        if window {
            ui.login_window = enabled;
        } else {
            ui.login_service = enabled;
        }
        let after = ui.login_service || ui.login_window;
        self.save_ui();
        if before != after
            && let Some(ask) = &self.login_portal
        {
            ask(after);
        }
    }

    pub fn login_answered(&mut self, asked: bool, answer: &background::Answer) {
        let wanted = self.play.ui.login_service || self.play.ui.login_window;
        if !asked || !wanted {
            return;
        }
        let note = match answer {
            background::Answer::Set(true) => return,
            background::Answer::Set(false) | background::Answer::Refused => {
                tr("The desktop did not let Coldplate start when you log in.")
            }
            // i18n: {0} is what went wrong
            background::Answer::Failed(error) => trf(
                "Cannot ask the desktop to start Coldplate when you log in: {0}",
                &[error],
            ),
        };
        self.play.ui.login_service = false;
        self.play.ui.login_window = false;
        self.save_ui();
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_autostart(false);
        }
        self.refresh_app_settings();
        self.problem(&note);
    }

    pub(super) fn set_autostart(&mut self, enabled: bool) {
        if self.login_portal.is_some() {
            self.choose_login(false, enabled);
            if let Some(window) = self.window.upgrade() {
                window.global::<Play>().set_autostart(enabled);
            }
            return;
        }
        let Some(file) = self.login_file(false) else {
            return;
        };
        if let Err(error) = set_login_file(&file, enabled.then(autostart_entry)) {
            // i18n: {0} is a file, {1} what the system said went wrong
            self.problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
        }
        self.play.ui.login_service = file.exists();
        self.save_ui();
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_autostart(file.exists());
        }
    }

    fn rewrite_login_files(&mut self) {
        let delay = self.play.ui.start_delay;
        if let Some(file) = self.login_file(true).filter(|file| file.exists())
            && let Err(error) = set_login_file(&file, Some(app_autostart_entry(delay)))
        {
            self.problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
        }
    }

    pub(super) fn refresh_app_settings(&mut self) {
        let ui = &self.play.ui;
        let mut rows = self.language_rows();
        rows.extend(self.design_rows());
        let sending = self.demo_telemetry.map_or_else(telemetry::enabled, Ok);
        rows.extend([
            heading_row(&tr("Privacy")),
            switch_row(
                "telemetry",
                &tr("Send anonymous telemetry"),
                sending.as_ref().copied().unwrap_or(false),
            ),
            note_row(&tr(
                "To help choose what to test, Coldplate sends Aqua Computer models, system and app versions, \
                 package and session type to Cloudflare on first start and weekly. \
                 No serial numbers or readings are sent.",
            )),
        ]);
        if sending.is_err() {
            rows.push(note_row(&tr(
                "Coldplate cannot read the telemetry setting. Sending is off.",
            )));
        } else if self.demo_telemetry.is_some() {
            rows.push(note_row(&tr(
                "The demo sends nothing. This choice lasts until you close it.",
            )));
        } else if telemetry::HOST.is_empty() {
            rows.push(note_row(&tr(
                "This build has no telemetry server. It keeps your choice for later.",
            )));
        }
        rows.extend([
            heading_row(&tr("Units")),
            picker_row(
                "temperature",
                &tr("Temperatures in"),
                &["°C", "°F"],
                usize::from(ui.temperature == TemperatureUnit::Fahrenheit),
            ),
            picker_row(
                "flow",
                &tr("Flow in"),
                &["l/h", "l/min", "gal/h (US)", "gal/min (US)"],
                match ui.flow {
                    FlowUnit::LitrePerHour => 0,
                    FlowUnit::LitrePerMinute => 1,
                    FlowUnit::GallonPerHour => 2,
                    FlowUnit::GallonPerMinute => 3,
                },
            ),
            note_row(&tr(
                "Units apply wherever values are shown and typed: overview pages, the quick view, \
                 the data log and the pages that set up the device. Offsets and hysteresis stay in \
                 kelvin; exports write each value in the unit it is measured in.",
            )),
            heading_row(&tr("Application Start-Up")),
            switch_row(
                "autostart-app",
                &tr("Open the window when I log in"),
                self.starts_at_login(true),
            ),
            number_row(
                "start-delay",
                // i18n: how long Coldplate's window waits after the user logged in before it opens
                &tr("Wait after logging in (seconds)"),
                f64::from(ui.start_delay),
                1,
                0,
                (0.0, f64::from(MOST_START_DELAY)),
            ),
            note_row(&if self.tray_missing {
                tr(
                    "The wait holds for the window only. For fan control without the window, switch on \"Start \
                     the service when I log in\" on the Service page: the service starts at once and then waits \
                     its own start delay, set there.",
                )
            } else {
                tr(
                    "The wait holds for the window only. For fan control and the tray icon without the window, \
                     switch on \"Start the service when I log in\" on the Service page: the service starts at \
                     once and then waits its own start delay, set there.",
                )
            }),
            note_row(&if self.tray_missing {
                tray_note()
            } else {
                tr(
                    "The icon in the system tray belongs to the service and stays while it runs, with the window \
                     closed too. Its menu opens the window, switches global profiles, sets the input values marked \
                     for it and quits Coldplate. Closing the window leaves the service running.",
                )
            }),
            heading_row(&tr("Icon")),
            picker_row(
                "icon",
                // i18n: what the icon is made to look like: copper, black or white
                &tr("Finish"),
                &Finish::ALL.map(Finish::name),
                Finish::ALL
                    .iter()
                    .position(|finish| *finish == ui.icon)
                    .unwrap_or(0),
            ),
            note_row(&if std::env::var_os("FLATPAK_ID").is_some() {
                tr(
                    "The icon in the tray changes at once, and so does the open window's own icon where the \
                     desktop shows it, as in the window switcher of KDE Plasma. The task bar of KDE Plasma and \
                     the application menu keep the copper icon.",
                )
            } else {
                tr(
                    "The icon in the tray changes at once. The task bar and the application menu show the icon the \
                     desktop finds for Coldplate: for black or white, a copy is put into your own icon folder and \
                     the desktop is told to look again. A window that is open keeps the icon it was opened with.",
                )
            }),
        ]);
        rows.extend(self.zoom_rows());
        rows.extend(self.shortcut_rows());
        rows.extend([
            heading_row(&tr("Overview Pages")),
            button_row(
                "make-page",
                &tr("Add an OCTO Overview Page"),
            ),
            note_row(&tr(
                "An OCTO Coldplate has seen before can be unplugged. For a QUADRO, choose Add Overview Page on its System page.",
            )),
            heading_row(&tr("Menu Order")),
            note_row(&tr(
                "Puts the overview pages and the devices in the navigation in another order. The \
                 sections themselves keep their places.",
            )),
            button_row("edit-menu", &tr("Edit Menu Order")),
        ]);
        sync_props(&self.play.app_settings, rows);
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

    pub(super) fn set_app_setting(&mut self, key: &str, text: &str) {
        match key {
            "telemetry" => {
                let on = text == "1";
                if let Some(value) = &mut self.demo_telemetry {
                    *value = on;
                } else if let Err(error) = telemetry::set_enabled(on) {
                    // i18n: {0} is the file error
                    self.problem(&trf("Cannot save the telemetry setting. {0}", &[&error]));
                }
                self.refresh_app_settings();
                return;
            }
            "language" => {
                self.choose_language(text);
                self.refresh_event_log();
                return;
            }
            "design" => {
                self.choose_design(text);
                return;
            }
            "title-bar" => {
                self.play.ui.own_title_bar = text == "1";
                self.show_design();
            }
            "temperature" => {
                self.play.ui.temperature = if text == "1" {
                    TemperatureUnit::Fahrenheit
                } else {
                    TemperatureUnit::Celsius
                };
            }
            "flow" => {
                self.play.ui.flow = match text {
                    "1" => FlowUnit::LitrePerMinute,
                    "2" => FlowUnit::GallonPerHour,
                    "3" => FlowUnit::GallonPerMinute,
                    _ => FlowUnit::LitrePerHour,
                };
            }
            "autostart-app" if self.login_portal.is_some() => {
                self.choose_login(true, text == "1");
                self.refresh_app_settings();
                return;
            }
            "autostart-app" => {
                let delay = self.play.ui.start_delay;
                if let Some(file) = self.login_file(true)
                    && let Err(error) =
                        set_login_file(&file, (text == "1").then(|| app_autostart_entry(delay)))
                {
                    self.problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
                }
                self.play.ui.login_window = self.starts_at_login(true);
                self.save_ui();
                self.refresh_app_settings();
                return;
            }
            "icon" => {
                let Some(finish) = text
                    .parse::<usize>()
                    .ok()
                    .and_then(|choice| Finish::ALL.get(choice).copied())
                else {
                    return;
                };
                self.play.ui.icon = finish;
                self.send(Request::SetIcon { finish }, Awaiting::Other);
                if std::env::var_os("FLATPAK_ID").is_some() {
                    if let Some(window) = self.window.upgrade() {
                        crate::taskbar::show(window.window(), finish);
                    }
                } else if self.changes_desktop {
                    match icon::set_desktop_finish(finish) {
                        Ok(()) => icon::announce(),
                        Err(error) => self.problem(&match finish {
                            // i18n: {0} is what the system said went wrong
                            Finish::Copper => trf(
                                "The tray has the copper icon now, but the copy for the task bar could not be \
                                 written: {0}",
                                &[&error],
                            ),
                            // i18n: {0} is what the system said went wrong
                            Finish::Black => trf(
                                "The tray has the black icon now, but the copy for the task bar could not be \
                                 written: {0}",
                                &[&error],
                            ),
                            // i18n: {0} is what the system said went wrong
                            Finish::White => trf(
                                "The tray has the white icon now, but the copy for the task bar could not be \
                                 written: {0}",
                                &[&error],
                            ),
                        }),
                    }
                }
            }
            "start-delay" => {
                let Ok(seconds) = text.trim().parse::<f64>() else {
                    self.refresh_app_settings();
                    return;
                };
                self.play.ui.start_delay = seconds.clamp(0.0, f64::from(MOST_START_DELAY)) as u32;
                self.rewrite_login_files();
            }
            "make-page" => {
                self.add_starter_page();
                return;
            }
            "zoom" => {
                match text {
                    "0" => self.zoom_by(-1),
                    "2" => self.zoom_by(1),
                    _ => self.set_zoom(100),
                }
                return;
            }
            "reset-shortcuts" => {
                self.reset_shortcuts();
                return;
            }
            shortcut if shortcut.starts_with("shortcut:") => {
                self.capture_shortcut(&shortcut["shortcut:".len()..]);
                return;
            }
            "open-kept-folder" => {
                self.open_folder_of("kept");
            }
            "open-settings-folder" => {
                self.open_folder_of("settings");
                return;
            }
            "open-log-folder" => {
                self.open_folder_of("logs");
                return;
            }
            "open-screenshot-folder" => {
                self.open_folder_of("screenshots");
                return;
            }
            "edit-menu" => {
                if let Some(window) = self.window.upgrade() {
                    window.set_nav_open(true);
                    window.set_page(crate::Page::Sorting);
                }
                return;
            }
            "reset-event-log" => {
                if let Some(folder) = &self.events_folder {
                    for category in Category::ALL {
                        let _ = fs::remove_file(category.path_in(folder));
                    }
                }
                self.refresh_event_log();
                return;
            }
            _ => return,
        }
        self.save_ui();
        self.refresh_app_settings();
        if matches!(key, "temperature" | "flow") {
            self.refresh_static();
            self.units_changed();
            self.refresh_live();
        }
    }

    pub(super) fn refresh_event_log(&mut self) {
        let rows: Vec<EventLogRow> = Category::ALL
            .iter()
            .map(|&category| {
                let (name, about, on) = match category {
                    Category::Window => (
                        // i18n: the event log of what went wrong in Coldplate's window
                        tr("The window"),
                        tr("Problems the window had"),
                        self.play.ui.log_window,
                    ),
                    Category::Service => (
                        // i18n: the event log of what Coldplate's service did
                        tr("The service"),
                        tr("Starting and stopping, devices coming and going, what the service did and what went wrong"),
                        self.play.service.log_service,
                    ),
                    Category::Outputs => (
                        // i18n: the event log of the output actions that ran
                        tr("Output Actions"),
                        tr("Each run of an output action that is set to note its runs, with its name and message"),
                        self.play.service.log_outputs,
                    ),
                };
                EventLogRow {
                    name: name.into(),
                    about: about.into(),
                    on,
                }
            })
            .collect();
        let shown = self.event_log_shown;
        let text = self.event_log_text();
        if let Some(window) = self.window.upgrade() {
            let play = window.global::<Play>();
            play.set_event_logs(slint::ModelRc::new(slint::VecModel::from(rows)));
            play.set_event_log_shown(
                shown
                    .and_then(|shown| Category::ALL.iter().position(|&category| category == shown))
                    .map_or(-1, |place| place as i32),
            );
            play.set_event_log(text.into());
        }
    }

    fn event_log_text(&self) -> String {
        match (self.event_log_shown, &self.events_folder) {
            (Some(category), Some(folder)) => {
                let text = fs::read_to_string(category.path_in(folder)).unwrap_or_default();
                let lines: Vec<&str> = text.lines().collect();
                let newest = &lines[lines.len().saturating_sub(MOST_EVENT_LINES)..];
                if newest.is_empty() {
                    tr("Nothing has been noted yet.")
                } else {
                    newest.join("\n")
                }
            }
            _ => String::new(),
        }
    }

    pub(super) fn follow_event_log(&mut self) {
        if self.event_log_shown.is_none() {
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if window.get_page() != crate::Page::Settings {
            return;
        }
        let text = self.event_log_text();
        let play = window.global::<Play>();
        if play.get_event_log() != text.as_str() {
            play.set_event_log(text.into());
        }
    }

    fn event_log_file(&self, index: i32) -> Option<PathBuf> {
        usize::try_from(index)
            .ok()
            .and_then(|index| Category::ALL.get(index))
            .zip(self.events_folder.as_ref())
            .map(|(category, folder)| category.path_in(folder))
            .filter(|file| file.is_file())
    }

    pub(super) fn switch_event_log(&mut self, index: i32, on: bool) {
        match usize::try_from(index)
            .ok()
            .and_then(|index| Category::ALL.get(index))
        {
            Some(Category::Window) => {
                self.play.ui.log_window = on;
                self.save_ui();
            }
            Some(Category::Service) => {
                self.play.service.log_service = on;
                self.send_service();
            }
            Some(Category::Outputs) => {
                self.play.service.log_outputs = on;
                self.send_service();
            }
            None => return,
        }
        self.refresh_event_log();
    }

    pub(super) fn show_event_log(&mut self, index: i32) {
        if index >= 0 && self.event_log_file(index).is_none() {
            return;
        }
        self.event_log_shown = usize::try_from(index)
            .ok()
            .and_then(|index| Category::ALL.get(index).copied());
        self.refresh_event_log();
    }

    pub(super) fn open_event_log(&mut self, index: i32) {
        let Some(file) = self.event_log_file(index) else {
            return;
        };
        self.open_in_desktop(file);
    }

    pub(super) fn take_screenshot(&mut self) {
        self.hide_pairing();
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let taken = window.window().take_snapshot();
        let picture = match taken {
            Ok(picture) => picture,
            Err(error) => {
                // i18n: {0} is what went wrong
                self.problem(&trf("Cannot take a screenshot: {0}", &[&error]));
                return;
            }
        };
        let when = chrono::Local::now().naive_local();
        let folders = [self.screenshot_folder.clone(), self.own_screenshots.clone()];
        let mut failed = None;
        let mut saved = None;
        for folder in folders.into_iter().flatten() {
            match crate::screenshot::save(
                &folder,
                when,
                picture.width(),
                picture.height(),
                picture.as_bytes(),
            ) {
                Ok(path) => {
                    self.screenshot_folder = Some(folder);
                    saved = Some(path);
                    break;
                }
                Err(error) => failed = failed.or(Some(error)),
            }
        }
        let Some(path) = saved else {
            let reason = failed.map_or_else(
                || tr("there is no folder for screenshots"),
                |error| error.to_string(),
            );
            // i18n: {0} is what went wrong
            self.problem(&trf("Cannot save the screenshot: {0}", &[&reason]));
            return;
        };
        let app = window.global::<crate::App>();
        app.set_has_screenshots(true);
        window.global::<Play>().set_screenshot_folder(
            path.parent()
                .map(|folder| crate::screenshot::shown(folder).display().to_string())
                .unwrap_or_default()
                .into(),
        );
        self.show_notice(NOTICE_SCREENSHOT, &crate::screenshot::shown(&path));
    }

    pub fn set_screenshot_folder(&mut self, folder: &std::path::Path) {
        self.play.ui.screenshot_folder = folder.to_string_lossy().into_owned();
        self.save_ui();
        self.screenshot_folder = Some(folder.to_path_buf());
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_screenshot_folder(
                crate::screenshot::shown(folder)
                    .display()
                    .to_string()
                    .into(),
            );
            window
                .global::<crate::App>()
                .set_has_screenshots(folder.is_dir());
        }
    }

    pub(super) fn show_notice(&mut self, kind: i32, path: &std::path::Path) {
        self.show_notice_text(kind, &path.display().to_string());
    }

    pub(super) fn show_notice_text(&mut self, kind: i32, text: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<crate::App>();
        app.set_notice_kind(kind);
        app.set_notice(text.into());
        let weak = window.as_weak();
        self.notice_timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_secs(2),
            move || {
                if let Some(window) = weak.upgrade() {
                    window.global::<crate::App>().set_notice("".into());
                }
            },
        );
    }

    fn kept_folder(&self) -> Option<PathBuf> {
        let kept = self.data_folder.as_ref()?.join("kept");
        fs::read_dir(&kept)
            .is_ok_and(|mut sets| sets.next().is_some())
            .then_some(kept)
    }

    pub(super) fn open_folder_of(&mut self, which: &str) {
        let folder = match which {
            "settings" => self.config_folder.clone(),
            "logs" => self.data_folder.clone(),
            "kept" => self.kept_folder(),
            "screenshots" => self.screenshot_folder.clone(),
            _ => None,
        };
        let Some(folder) = folder else {
            return;
        };
        if !self.changes_desktop {
            return;
        }
        if which == "screenshots" {
            let _ = fs::create_dir_all(&folder);
        }
        self.open_in_desktop(folder);
    }

    fn open_in_desktop(&self, file: PathBuf) {
        if !self.changes_desktop {
            return;
        }
        std::thread::spawn(move || {
            let opened = std::process::Command::new("xdg-open")
                .arg(&file)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if !opened {
                eprintln!("cannot open {}", file.display());
            }
        });
    }

    pub(super) fn refresh_service_settings(&mut self) {
        let service = &self.play.service;
        let monitor = service.monitor;
        let modules = service.modules;
        let guard = vec![
            switch_row(
                "guard",
                &tr("Automatic maintenance mode"),
                service.guard_shutdown,
            ),
            note_row(&tr(
                "Becomes active if the computer was shut down three times in a row by the Coldplate service: \
                 by an output action, each time within ten minutes of the service starting.",
            )),
        ];
        let mut guard = guard;
        guard.push(note_row(&if self.play.shutdowns.is_empty() {
            tr("No output action has shut the computer down or restarted it yet.")
        } else {
            let times: Vec<String> = self
                .play
                .shutdowns
                .iter()
                .map(|time| super::time_text(*time))
                .collect();
            // i18n: {0} lists up to three days with their time of day, the oldest first
            trf(
                "Shut down or restarted by an output action, the last times: {0}",
                &[&times.join("; ")],
            )
        }));
        sync_props(&self.play.guard_settings, guard);
        let module_rows = vec![
            heading_row(&tr("Active Automation Modules")),
            switch_row("module-inputs", &tr("Input Values"), modules.inputs),
            switch_row(
                "module-virtual-sensors",
                &tr("Virtual Sensors"),
                modules.virtual_sensors,
            ),
            switch_row("module-outputs", &tr("Output Actions"), modules.outputs),
            switch_row("module-profiles", &tr("Global Profiles"), modules.profiles),
            switch_row("module-hotkeys", &tr("Hotkeys"), modules.hotkeys),
            note_row(&tr(
                "A part that is switched off rests at once: input values have no value, virtual sensors keep \
                 the value they last had, output actions do nothing, the active global profile stays, hotkeys \
                 do nothing. Switched on again, input values start from their startup value, or from their last \
                 value where they keep it, and an output action whose blocks say so runs at once.",
            )),
        ];
        sync_props(&self.play.module_settings, module_rows);
        let running = service.running();
        if let Some(window) = self.window.upgrade() {
            let play = window.global::<Play>();
            play.set_maintenance(service.maintenance);
            window
                .global::<crate::App>()
                .set_safe_mode(service.safe_mode);
            play.set_inputs_running(running.inputs);
            play.set_sensors_running(running.virtual_sensors);
            play.set_outputs_running(running.outputs);
            play.set_profiles_running(running.profiles);
            play.set_hotkeys_running(running.hotkeys);
        }
        let administration = vec![
            heading_row(&tr("When the OCTO Has Other Settings")),
            note_row(&tr(
                "The OCTO can start again with other settings than its active profile, for example \
                 after the computer was switched off, or be given other settings by another program. \
                 Coldplate notes it in the event log either way.",
            )),
            picker_row(
                "restart",
                // i18n: what Coldplate does when the device has settings other than its active profile that Coldplate did not write
                &tr("What to do"),
                &[
                    // i18n: one of three things to do when the device has other settings than its profile
                    tr_static("Ask"),
                    // i18n: one of three things to do when the device has other settings than its profile
                    tr_static("Put the active profile back"),
                    // i18n: one of three things to do when the device has other settings than its profile
                    tr_static("Do nothing"),
                ],
                match service.restart {
                    RestartChoice::Ask => 0,
                    RestartChoice::PutBack => 1,
                    RestartChoice::Nothing => 2,
                },
            ),
            // i18n: a heading on the Service page, above the start delay
            heading_row(&tr("When the Service Starts")),
            number_row(
                "service-start-delay",
                &tr("Start delay in seconds"),
                f64::from(service.start_delay),
                1,
                0,
                (0.0, f64::from(coldplate_ipc::MOST_START_DELAY)),
            ),
            note_row(&tr(
                "After each start, however it was started, the service waits this long before it opens the \
                 device, reads this computer's sensors and runs the automation. It answers the window at once.",
            )),
            // i18n: a heading on the Service page, above the alert delay that holds after each service start and each wake from sleep
            heading_row(&tr("Alerts After a Start or Waking From Sleep")),
            number_row(
                "service-wake-hold",
                &tr("Alert delay in seconds"),
                f64::from(service.wake_hold),
                1,
                0,
                (0.0, f64::from(coldplate_ipc::MOST_WAKE_HOLD)),
            ),
            note_row(&tr(
                "Output actions that alert (a message, notification, sound, log line, e-mail or MQTT message, \
                 shutting down or restarting) wait this long after each start of the service, once its start \
                 delay is over, and after the computer wakes from sleep. So a pump still speeding up or a sensor \
                 not yet read does not set them off. One still due afterwards runs then. Nothing that sets the \
                 device or its fans waits.",
            )),
        ];
        sync_props(&self.play.service_settings, administration);
        let mut rows = vec![
            heading_row(&tr("Hardware Monitoring")),
            note_row(&tr(
                "Switch off what gets in the way of other monitoring programs, or what you do not want read.",
            )),
            switch_row(
                "processor",
                &tr("Processor: load, frequency, temperature"),
                monitor.processor,
            ),
            switch_row("graphics", &tr("Graphics cards"), monitor.graphics),
            // i18n: the computer's working memory (RAM), one of the parts the hardware monitor reads
            switch_row("memory", &trc("hardware monitor", "Memory"), monitor.memory),
            switch_row(
                "boards",
                &tr("Mainboard and other sensor chips"),
                monitor.boards,
            ),
            switch_row(
                "aquaero",
                // i18n: a switch on the Service page; aquaero is a device's name, kept as it is
                &tr("aquaero over USB: sensors, aquabus pumps, fans and other outputs"),
                monitor.aquaero,
            ),
            switch_row(
                "quadro",
                // i18n: QUADRO is the name of a device
                &tr("QUADRO over USB: its own sensors and fans"),
                monitor.quadro,
            ),
            switch_row(
                "drives",
                &tr("Drives: how full, temperature"),
                monitor.drives,
            ),
            // i18n: a note under the switch for drives on the Service page; drivetemp is the name of a
            // i18n: kernel driver, kept as it is
            note_row(&tr(
                "Drive temperatures are read every second. The kernel's drivetemp documentation says such reads can keep some hard disks from going to sleep.",
            )),
        ];
        if crate::screenshot::sandboxed() {
            rows.push(note_row(&tr(
                "In the Flatpak, how full a drive is can be read only for the drive that holds your home folder.",
            )));
        }
        rows.extend([
            switch_row(
                "network",
                &tr("Network: speed, data, utilization"),
                monitor.network,
            ),
            switch_row(
                "power-supplies",
                &tr("Power supplies and batteries"),
                monitor.power_supplies,
            ),
            note_row(&tr(
                "A part switched off goes from every list at once; what reads one of its values gets that \
                 value's fallback. The time is always there, in local time and in UTC.",
            )),
        ]);
        sync_props(&self.play.monitor_settings, rows);
        let web = self.play.service.web;
        let web_rows = vec![
            switch_row("web-on", &tr("Serve the web page in this network"), web.on),
            number_row(
                "web-port",
                // i18n: label; the number of the network port the web page is served at follows
                &tr("Port"),
                f64::from(web.port),
                1,
                0,
                (f64::from(coldplate_ipc::LOWEST_WEB_PORT), 65_535.0),
            ),
        ];
        sync_props(&self.play.web_settings, web_rows);
        self.refresh_web();
        self.refresh_audio_settings();
        self.refresh_event_log();
    }

    pub(super) fn set_service_setting(&mut self, key: &str, text: &str) {
        let on = text == "1";
        let service = &mut self.play.service;
        let locked = service.maintenance;
        match key {
            "maintenance" => service.maintenance = on,
            "safe-mode" => service.safe_mode = on,
            "service-start-delay" => {
                let Ok(seconds) = text.trim().parse::<f64>() else {
                    self.refresh_service_settings();
                    return;
                };
                service.start_delay =
                    seconds.clamp(0.0, f64::from(coldplate_ipc::MOST_START_DELAY)) as u32;
            }
            "service-wake-hold" => {
                let Ok(seconds) = text.trim().parse::<f64>() else {
                    self.refresh_service_settings();
                    return;
                };
                service.wake_hold =
                    seconds.clamp(0.0, f64::from(coldplate_ipc::MOST_WAKE_HOLD)) as u32;
            }
            "guard" if !locked => service.guard_shutdown = on,
            "module-inputs" if !locked => service.modules.inputs = on,
            "module-virtual-sensors" if !locked => service.modules.virtual_sensors = on,
            "module-outputs" if !locked => service.modules.outputs = on,
            "module-profiles" if !locked => service.modules.profiles = on,
            "module-hotkeys" if !locked => service.modules.hotkeys = on,
            "restart" => {
                service.restart = match text {
                    "1" => RestartChoice::PutBack,
                    "2" => RestartChoice::Nothing,
                    _ => RestartChoice::Ask,
                }
            }
            "processor" => service.monitor.processor = on,
            "graphics" => service.monitor.graphics = on,
            "memory" => service.monitor.memory = on,
            "drives" => service.monitor.drives = on,
            "network" => service.monitor.network = on,
            "boards" => service.monitor.boards = on,
            "power-supplies" => service.monitor.power_supplies = on,
            "aquaero" => service.monitor.aquaero = on,
            "quadro" => service.monitor.quadro = on,
            "web-on" => service.web.on = on,
            "web-port" => {
                let Ok(port) = text.trim().parse::<f64>() else {
                    self.refresh_service_settings();
                    return;
                };
                service.web.port =
                    port.clamp(f64::from(coldplate_ipc::LOWEST_WEB_PORT), 65_535.0) as u16;
            }
            _ => return,
        }
        self.send_service();
        self.refresh_service_settings();
    }

    pub(super) fn refresh_accounts(&mut self) {
        let accounts = &self.play.accounts;
        let mut rows = Vec::new();
        let tested = |rows: &mut Vec<PropRow>, kind: AccountKind, name: &str| {
            if let Some(outcome) = self.play.account_tests.get(&(kind, name.to_string())) {
                rows.push(note_row(&outcome.text()));
            }
        };
        let port_row = |key: &str, port: u16| {
            refusing(number_row(
                key,
                &tr("Port (0: the usual one)"),
                f64::from(port),
                1,
                0,
                (0.0, 65_535.0),
            ))
        };
        for (index, account) in accounts.mail.iter().enumerate() {
            let key = |what: &str| format!("mail{index}-{what}");
            // i18n: {0} is the name the user gave the account
            rows.push(heading_row(&trf("E-Mail Account: {0}", &[&account.name])));
            rows.push(text_row(&key("name"), &tr("Name"), &account.name));
            rows.push(text_row(&key("server"), &tr("Server"), &account.server));
            rows.push(port_row(&key("port"), account.port));
            let connections = Security::ALL.map(|security| match security {
                // i18n: how the connection to a mail server is protected: as the port and the server allow
                Security::Automatic => tr_static("Automatic"),
                Security::Tls => tr_static("Protected (TLS)"),
                Security::StartTls => tr_static("Protected once agreed (STARTTLS)"),
                Security::None => tr_static("Not protected"),
            });
            rows.push(picker_row(
                &key("security"),
                &tr("Connection"),
                &connections,
                Security::ALL
                    .iter()
                    .position(|known| *known == account.security)
                    .unwrap_or(0),
            ));
            if account.security == Security::Automatic {
                rows.push(note_row(&tr(
                    "Automatic: on port 465 the connection is protected from the start; on any other port it \
                     is protected once the server agrees, and stays unprotected where the server offers no \
                     protection. The password is then sent only to a server on this computer.",
                )));
            }
            rows.push(text_row(&key("user"), &tr("User name"), &account.user));
            rows.push(text_row(&key("password"), &tr("New password"), ""));
            rows.push(text_row(
                &key("sender-name"),
                // i18n: the name e-mails are sent under, beside the sender address
                &tr("Sender name"),
                account.name_shown(),
            ));
            rows.push(text_row(
                &key("from"),
                &tr("Sender address"),
                account.address(),
            ));
            // i18n: a button; the e-mail goes to the account's own sender address
            rows.push(button_row(&key("test"), &tr("Send a Test E-Mail")));
            tested(&mut rows, AccountKind::Mail, &account.name);
            rows.push(button_row(&key("remove"), &tr("Remove This Account")));
        }
        rows.push(button_row("mail-add", &tr("Add an E-Mail Account")));
        for (index, account) in accounts.mqtt.iter().enumerate() {
            let key = |what: &str| format!("mqtt{index}-{what}");
            // i18n: {0} is the name the user gave the account
            rows.push(heading_row(&trf("MQTT Account: {0}", &[&account.name])));
            rows.push(text_row(&key("name"), &tr("Name"), &account.name));
            rows.push(text_row(&key("server"), &tr("Server"), &account.server));
            rows.push(port_row(&key("port"), account.port));
            rows.push(switch_row(
                &key("tls"),
                &tr("Protected connection (TLS)"),
                account.tls,
            ));
            rows.push(text_row(&key("user"), &tr("User name"), &account.user));
            rows.push(text_row(&key("password"), &tr("New password"), ""));
            rows.push(button_row(
                &key("test"),
                // i18n: a button; {0} is the topic the test message is published under
                &trf(
                    "Send a Test Message, Topic \u{201c}{0}\u{201d}",
                    &[&MQTT_TEST_TOPIC],
                ),
            ));
            tested(&mut rows, AccountKind::Mqtt, &account.name);
            rows.push(button_row(&key("remove"), &tr("Remove This Account")));
        }
        rows.push(button_row("mqtt-add", &tr("Add an MQTT Account")));
        rows.push(note_row(&tr(
            "A password is sent to the service once and not shown again; leave the field empty to keep the one it has.",
        )));
        sync_props(&self.play.account_settings, rows);
    }

    fn test_account(&mut self, kind: AccountKind, name: String) {
        self.play
            .account_tests
            .insert((kind, name.clone()), Tested::Sending);
        self.send(
            Request::TestAccount {
                kind,
                name: name.clone(),
            },
            Awaiting::AccountTest(kind, name),
        );
        self.refresh_accounts();
    }

    pub(super) fn account_test_refused(
        &mut self,
        kind: AccountKind,
        name: String,
        message: String,
    ) {
        let key = (kind, name);
        if self.play.account_tests.get(&key) == Some(&Tested::Sending) {
            self.play.account_tests.insert(key, Tested::Failed(message));
            self.refresh_accounts();
        }
    }

    pub(super) fn account_tested(
        &mut self,
        kind: AccountKind,
        name: String,
        problem: Option<String>,
    ) {
        let outcome = match problem {
            None => Tested::Sent,
            Some(problem) => Tested::Failed(problem),
        };
        self.play.account_tests.insert((kind, name), outcome);
        self.refresh_accounts();
    }

    pub(super) fn set_account_setting(&mut self, key: &str, text: &str) {
        let test = |prefix: &str, names: Vec<&String>| {
            let index: usize = key
                .strip_prefix(prefix)?
                .strip_suffix("-test")?
                .parse()
                .ok()?;
            names.get(index).map(|name| (*name).clone())
        };
        let accounts = &self.play.accounts;
        if let Some(name) = test("mail", accounts.mail.iter().map(|a| &a.name).collect()) {
            self.test_account(AccountKind::Mail, name);
            return;
        }
        if let Some(name) = test("mqtt", accounts.mqtt.iter().map(|a| &a.name).collect()) {
            self.test_account(AccountKind::Mqtt, name);
            return;
        }
        let accounts = &mut self.play.accounts;
        let line = |text: &str| text.trim().chars().take(200).collect::<String>();
        let named = |text: &str, taken: Vec<&str>| {
            let name: String = text.trim().chars().take(40).collect();
            (!name.is_empty() && !taken.contains(&name.as_str())).then_some(name)
        };
        if key == "mail-add" {
            let taken: Vec<&str> = accounts
                .mail
                .iter()
                .map(|account| account.name.as_str())
                .collect();
            let name = super::data::free_id("mail", &taken);
            accounts.mail.push(MailAccount {
                name,
                port: MAIL_PORT,
                security: Security::Automatic,
                ..MailAccount::default()
            });
        } else if key == "mqtt-add" {
            let taken: Vec<&str> = accounts
                .mqtt
                .iter()
                .map(|account| account.name.as_str())
                .collect();
            let name = super::data::free_id("mqtt", &taken);
            accounts.mqtt.push(MqttAccount {
                name,
                port: MQTT_PORT,
                ..MqttAccount::default()
            });
        } else if let Some((index, what)) = key
            .strip_prefix("mail")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(index, what)| Some((index.parse::<usize>().ok()?, what)))
        {
            if index >= accounts.mail.len() {
                return;
            }
            if what == "remove" {
                accounts.mail.remove(index);
            } else {
                let taken: Vec<&str> = accounts
                    .mail
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(_, account)| account.name.as_str())
                    .collect();
                let new_name = named(text, taken);
                let account = &mut accounts.mail[index];
                match what {
                    "name" => match new_name {
                        Some(name) => account.name = name,
                        None => return,
                    },
                    "server" => account.server = line(text),
                    "port" => {
                        account.port = text
                            .parse::<f64>()
                            .map_or(account.port, |port| port.clamp(0.0, 65_535.0) as u16)
                    }
                    "security" => {
                        match text
                            .parse::<usize>()
                            .ok()
                            .and_then(|at| Security::ALL.get(at))
                        {
                            Some(security) => account.security = *security,
                            None => return,
                        }
                    }
                    "user" => account.user = line(text),
                    "password" => {
                        if text.is_empty() {
                            return;
                        }
                        account.password = text.chars().take(200).collect();
                    }
                    "sender-name" => {
                        account.from = account.address().to_string();
                        account.sender_name = line(text);
                    }
                    "from" => {
                        if account.sender_name.is_empty() {
                            account.sender_name = account.name_shown().to_string();
                        }
                        account.from = line(text);
                    }
                    _ => return,
                }
            }
        } else if let Some((index, what)) = key
            .strip_prefix("mqtt")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(index, what)| Some((index.parse::<usize>().ok()?, what)))
        {
            if index >= accounts.mqtt.len() {
                return;
            }
            if what == "remove" {
                accounts.mqtt.remove(index);
            } else {
                let taken: Vec<&str> = accounts
                    .mqtt
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(_, account)| account.name.as_str())
                    .collect();
                let new_name = named(text, taken);
                let account = &mut accounts.mqtt[index];
                match what {
                    "name" => match new_name {
                        Some(name) => account.name = name,
                        None => return,
                    },
                    "server" => account.server = line(text),
                    "port" => {
                        account.port = text
                            .parse::<f64>()
                            .map_or(account.port, |port| port.clamp(0.0, 65_535.0) as u16)
                    }
                    "tls" => account.tls = text == "1",
                    "user" => account.user = line(text),
                    "password" => {
                        if text.is_empty() {
                            return;
                        }
                        account.password = text.chars().take(200).collect();
                    }
                    _ => return,
                }
            }
        } else {
            return;
        }
        let accounts = self.play.accounts.clone();
        self.send(Request::SetAccounts { accounts }, Awaiting::Play);
        self.play.accounts = self.play.accounts.without_passwords();
        self.refresh_accounts();
    }
}
