use std::rc::Rc;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{ControlKind, Deed, GlobalProfile};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::super::play::{outline, rgb};
use super::super::{Controller, sync};
use crate::{DeedTile, Pages};

pub(super) const MOST_DEEDS: usize = 16;

pub(super) fn tiles_model(tiles: Vec<DeedTile>) -> ModelRc<DeedTile> {
    ModelRc::from(Rc::new(VecModel::from(tiles)))
}

pub(super) fn same_tiles(a: &ModelRc<DeedTile>, b: &ModelRc<DeedTile>) -> bool {
    a.row_count() == b.row_count() && a.iter().zip(b.iter()).all(|(a, b)| a == b)
}

pub(super) fn change_deeds(deeds: &mut Vec<Deed>, what: &str, text: &str, listed: &[Deed]) -> bool {
    if what == "do-add" {
        let deed = text
            .trim()
            .parse()
            .ok()
            .and_then(|at: usize| listed.get(at));
        let Some(deed) = deed.filter(|_| deeds.len() < MOST_DEEDS) else {
            return false;
        };
        deeds.push(deed.clone());
        return true;
    }
    let place = what
        .strip_prefix("do")
        .and_then(|rest| rest.strip_suffix("-remove"))
        .and_then(|place| place.parse::<usize>().ok())
        .filter(|place| *place < deeds.len());
    if let Some(place) = place {
        deeds.remove(place);
    }
    place.is_some()
}

impl Controller {
    pub(super) fn page_names(&self) -> Vec<String> {
        self.window.upgrade().map_or_else(Vec::new, |window| {
            window
                .global::<Pages>()
                .get_pages()
                .iter()
                .map(|page| page.name.to_string())
                .collect()
        })
    }

    fn deed_tile(&self, deed: &Deed, pages: &[String]) -> DeedTile {
        let page_tile = |page: &str, icon: &str, detail: String| DeedTile {
            name: page.into(),
            detail: detail.into(),
            icon: icon.into(),
            plain: true,
            missing: !pages.iter().any(|known| known == page),
            // i18n: the heading of the overview pages an action can show
            group: tr("Desktop Pages").into(),
            ..DeedTile::default()
        };
        let mut tile = match deed {
            Deed::GlobalProfile { profile } => {
                let index = usize::from(*profile).wrapping_sub(1);
                let known = self.play.profiles.profiles.get(index);
                let fallback = GlobalProfile::default();
                DeedTile {
                    name: known
                        .map_or_else(
                            // i18n: {0} is the number of a global profile
                            || trf("Global profile {0}", &[profile]),
                            |one| one.name.clone(),
                        )
                        .into(),
                    detail: tr("Global profile").into(),
                    number: i32::from(*profile),
                    icon: outline(&known.unwrap_or(&fallback).icon).into(),
                    colour: rgb(known.unwrap_or(&fallback).colour_at(index)),
                    missing: known.is_none(),
                    group: tr("Global Profiles").into(),
                    ..DeedTile::default()
                }
            }
            Deed::DeviceProfile { profile, serial } => {
                let device = if serial.is_empty() {
                    // i18n: the device whose profile an action loads: whichever OCTO is connected
                    tr("any OCTO")
                } else {
                    format!("OCTO {serial}")
                };
                let index = usize::from(*profile).wrapping_sub(1);
                let own = self
                    .device
                    .as_ref()
                    .is_some_and(|octo| octo.serial == *serial);
                let detail = if serial.is_empty() || own {
                    format!("{} \u{b7} {device}", self.profile_name(*profile))
                } else {
                    device.clone()
                };
                DeedTile {
                    // i18n: an action of a global profile or a hotkey; {0} is the number of one of the
                    // i18n: device's own profiles. Which device follows on a second line
                    name: trf("Load device profile {0}", &[profile]).into(),
                    detail: detail.into(),
                    number: i32::from(*profile),
                    colour: rgb(GlobalProfile::default().colour_at(index)),
                    group: device.into(),
                    ..DeedTile::default()
                }
            }
            Deed::Press { input, control } => {
                let known = self.play.inputs.iter().find(|known| known.id == *input);
                let button = known.and_then(|input| {
                    let mut controls = input.controls.iter();
                    controls.find(|known| known.id == *control && known.kind == ControlKind::Action)
                });
                DeedTile {
                    name: button.map_or(control, |button| &button.name).into(),
                    detail: known.map_or(input, |input| &input.name).into(),
                    icon: outline("bolt").into(),
                    plain: true,
                    missing: button.is_none(),
                    group: tr("Input Values").into(),
                    ..DeedTile::default()
                }
            }
            Deed::DesktopPage { page } if page.is_empty() => DeedTile {
                missing: false,
                // i18n: an action: takes the overview page off the desktop
                ..page_tile(&tr("Close desktop pages"), "desktop", tr("Desktop page"))
            },
            // i18n: what an action does with an overview page: it puts it on the desktop
            Deed::DesktopPage { page } => page_tile(page, "desktop", tr("Desktop page")),
            Deed::ShowPage { page } => DeedTile {
                // i18n: the heading of the overview pages an action can open in Coldplate's window
                group: tr("Pages in the Window").into(),
                // i18n: what an action does with an overview page: it opens it in Coldplate's window
                ..page_tile(page, "window", tr("Show in the window"))
            },
        };
        if tile.missing {
            // i18n: on an action whose profile, page or input value was deleted
            tile.detail = tr("No longer there").into();
        }
        tile
    }

    pub(super) fn deed_tiles(&self, deeds: &[Deed]) -> Vec<DeedTile> {
        let pages = self.page_names();
        deeds
            .iter()
            .map(|deed| self.deed_tile(deed, &pages))
            .collect()
    }

    pub(in crate::controller) fn list_deeds(&mut self, for_hotkey: bool) {
        let mut listed = Vec::new();
        if for_hotkey {
            let count = self.play.profiles.profiles.len() as u8;
            listed.extend((1..=count).map(|profile| Deed::GlobalProfile { profile }));
        } else {
            let octo = self.device.as_ref().map(|octo| octo.serial.clone());
            let octo = octo.filter(|serial| !serial.is_empty());
            let any = |deed: &Deed| matches!(deed, Deed::DeviceProfile { serial, .. } if serial.is_empty());
            let any_octo = octo.is_none()
                || self
                    .play
                    .profiles
                    .profiles
                    .iter()
                    .any(|profile| profile.actions.iter().any(any));
            for serial in octo.into_iter().chain(any_octo.then(String::new)) {
                listed.extend((1..=4).map(|profile| Deed::DeviceProfile {
                    profile,
                    serial: serial.clone(),
                }));
            }
        }
        for input in &self.play.inputs {
            let actions = input
                .controls
                .iter()
                .filter(|one| one.kind == ControlKind::Action);
            listed.extend(actions.map(|control| Deed::Press {
                input: input.id.clone(),
                control: control.id.clone(),
            }));
        }
        let pages = self.page_names();
        listed.push(Deed::DesktopPage {
            page: String::new(),
        });
        listed.extend(pages.iter().cloned().map(|page| Deed::DesktopPage { page }));
        if !for_hotkey {
            listed.extend(pages.into_iter().map(|page| Deed::ShowPage { page }));
        }
        let mut tiles = self.deed_tiles(&listed);
        for place in (1..tiles.len()).rev() {
            if tiles[place].group == tiles[place - 1].group {
                tiles[place].group = Default::default();
            }
        }
        sync(&self.play.deed_choices, tiles);
        self.play.deeds_listed = listed;
    }
}
