use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{ControlKind, Deed};
use slint::ComponentHandle;

use super::super::Controller;
use super::super::props::{SECOND_LINE, picker_row};
use crate::{Pages, PropRow};

const MOST_DEEDS: usize = 16;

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

pub(super) fn deed_words(deed: &Deed) -> String {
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

pub(super) fn deed_rows(
    rows: &mut Vec<PropRow>,
    prefix: &str,
    deeds: &[Deed],
    offered: &[(String, Deed)],
) {
    for (place, deed) in deeds.iter().enumerate() {
        let mut names: Vec<String> = offered.iter().map(|(name, _)| name.clone()).collect();
        let chosen = offered
            .iter()
            .position(|(_, known)| known == deed)
            .unwrap_or_else(|| {
                names.push(match deed {
                    Deed::DeviceProfile { profile, serial } => {
                        device_profile_words(*profile, serial, "")
                    }
                    // i18n: {0} says what a hotkey or a profile was set to do
                    _ => trf("{0} (no longer there)", &[&deed_words(deed)]),
                });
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

pub(super) fn change_deeds(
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

impl Controller {
    pub(super) fn page_names(&self) -> Vec<String> {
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

    pub(super) fn deeds_offered(&self, for_hotkey: bool) -> Vec<(String, Deed)> {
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
}
