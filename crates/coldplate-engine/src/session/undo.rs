use coldplate_ipc::{Deed, Event, Request, SettingChange, hex, is_pump};
use coldplate_proto::octo::{Fan, FanMode, NameSlot, Setting, Settings};

use super::asks::changes_of;
use super::{Device, Session};
use crate::fans;

const MOST_UNDO: usize = 20;

type Fans = [Held; Fan::COUNT];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Held {
    back: Option<i32>,
    apart: bool,
}

#[derive(Default)]
pub(super) struct Holds {
    pub(super) fans: Fans,
    told: Fans,
    place: Option<(u64, i32)>,
    trimmed_profile: Option<i32>,
}

pub(super) struct Undo {
    id: u64,
    pub(super) trim: Option<f64>,
    pub(super) back: Vec<Request>,
    left: Option<Vec<Request>>,
    place: Option<(u64, i32)>,
    holds: [Fans; 2],
}

fn whole(settings: &Settings) -> Request {
    Request::WriteSettings {
        report: hex::encode(settings.as_report()),
    }
}

impl Holds {
    pub(super) fn go_back(&mut self, undo: &Undo) {
        let [before, after] = &undo.holds;
        for ((held, before), after) in self.fans.iter_mut().zip(before).zip(after) {
            if held == after {
                *held = *before;
            }
        }
    }

    pub(super) fn end_apart(&mut self) {
        for held in &mut self.fans {
            held.apart = false;
        }
    }
}

impl Session {
    pub(super) fn held_back(&self) -> Vec<Option<i32>> {
        self.web.holds.fans.iter().map(|held| held.back).collect()
    }

    pub(super) fn held_apart(&self) -> Vec<bool> {
        let trimmed = self.trim() != 0.0;
        let fans = self.web.holds.fans.iter();
        fans.map(|held| held.apart && trimmed).collect()
    }

    pub(super) fn remember_hold(&mut self, fan: Fan, mode: i32, stay: bool) {
        let apart = self.trim() != 0.0;
        let held = &mut self.web.holds.fans[fan.index()];
        let back = Some(mode).filter(|mode| *mode != 0).or(held.back);
        held.back = back.filter(|_| !stay);
        held.apart |= apart;
    }

    pub(super) fn settle_holds(&mut self) {
        let trimmed = self.trim() != 0.0;
        let elsewhere = self.web.trim.1 != 0.0 && !trimmed;
        let (Some(place), Some(device)) = (self.place(), &self.device) else {
            return;
        };
        let holds = &mut self.web.holds;
        let (connection, profile) = holds.place.replace(place).unwrap_or(place);
        let same = (connection, profile) == place;
        let trims = trimmed && holds.trimmed_profile.is_none_or(|before| before == place.1);
        if !elsewhere {
            holds.trimmed_profile = Some(place.1);
        }
        for (fan, held) in Fan::all().zip(&mut holds.fans) {
            let preset = device.settings.mode(fan) == FanMode::PowerPreset;
            held.back = held.back.filter(|_| same && preset);
            held.apart &= elsewhere || (trims && preset);
        }
    }

    pub(super) fn tell_holds(&mut self, events: &mut Vec<Event>) {
        self.settle_holds();
        if self.web.holds.told != self.web.holds.fans {
            self.web.holds.told = self.web.holds.fans;
            events.push(self.overrides_event());
        }
    }

    pub(super) fn take_undo(&mut self, id: u64) -> Option<Undo> {
        self.web.undo.last().filter(|undo| undo.id == id)?;
        let undo = self.web.undo.pop()?;
        let anywhere = matches!(undo.back[..], [Request::SwitchGlobalProfile { .. }]);
        let there = anywhere || undo.place == self.place();
        let same = undo.left == self.all_as_now(&undo.back);
        (there && same && !self.closes_a_loop(&undo.back)).then_some(undo)
    }

    pub(super) fn remember_undo(
        &mut self,
        trim: Option<f64>,
        back: Option<Vec<Request>>,
        holds_before: Fans,
    ) -> u64 {
        self.settle_holds();
        let back = back.unwrap_or_default();
        self.web.changes += 1;
        let undo = Undo {
            id: self.web.changes,
            trim,
            left: self.all_as_now(&back),
            back,
            place: self.place(),
            holds: [holds_before, self.web.holds.fans],
        };
        if self.web.undo.len() == MOST_UNDO {
            self.web.undo.remove(0);
        }
        self.web.undo.push(undo);
        self.web.changes
    }

    fn place(&self) -> Option<(u64, i32)> {
        let settings = &self.device.as_ref()?.settings;
        Some((self.octo_connection, settings.get(Setting::ActiveProfile)))
    }

    fn all_as_now(&self, requests: &[Request]) -> Option<Vec<Request>> {
        let mut left = Vec::new();
        for request in requests {
            match request {
                Request::SwitchProfile { profile, .. } => {
                    let device = self.device.as_ref()?;
                    left.push(whole(&device.settings));
                    left.push(whole(&Self::stored_profile(device, *profile).ok()?));
                }
                Request::SwitchGlobalProfile { profile, .. } => {
                    let device = self.device.as_ref()?;
                    left.push(Request::SwitchGlobalProfile {
                        profile: self.active_profile,
                        again: false,
                        ask: false,
                    });
                    left.push(Request::SetGlobalProfiles {
                        profiles: self.config.play.profiles.clone(),
                    });
                    if let Some(loaded) = self.loaded_by(device, *profile) {
                        left.push(whole(&Self::stored_profile(device, loaded).ok()?));
                    }
                }
                other => left.push(self.as_now(other)?),
            }
        }
        Some(left)
    }

    fn closes_a_loop(&self, requests: &[Request]) -> bool {
        let Some(device) = &self.device else {
            return false;
        };
        let now = &device.settings;
        requests.iter().any(|request| match request {
            Request::SetSettings { changes } => {
                Self::edited_settings(now, changes).is_ok_and(|next| {
                    Fan::all().any(|fan| {
                        next.mode(fan) != now.mode(fan)
                            && fans::follows_itself(&next, fan, i32::from(next.mode(fan)))
                    })
                })
            }
            _ => false,
        })
    }

    pub(super) fn way_back(&self, request: &Request) -> Option<Request> {
        match request {
            Request::SwitchProfile { profile, .. } => {
                let device = self.device.as_ref()?;
                let before = u8::try_from(device.settings.get(Setting::ActiveProfile)).ok()?;
                (before != *profile && Self::matches_profile(device)).then_some(
                    Request::SwitchProfile {
                        profile: before,
                        alarm_now: false,
                        put_back: None,
                    },
                )
            }
            Request::SwitchGlobalProfile { profile, .. } => {
                let device = self.device.as_ref()?;
                let before = self.active_profile;
                let same = match (
                    self.loaded_by(device, before),
                    self.loaded_by(device, *profile),
                ) {
                    (Some(loaded), _) => {
                        i32::from(loaded) == device.settings.get(Setting::ActiveProfile)
                    }
                    (None, loaded) => loaded.is_none(),
                };
                let known = self.config.play.profiles.has(before) && before != *profile;
                let whole = [before, *profile]
                    .iter()
                    .all(|&global| self.only_loads(device, global));
                (known && same && whole && Self::matches_profile(device)).then_some(
                    Request::SwitchGlobalProfile {
                        profile: before,
                        again: false,
                        ask: true,
                    },
                )
            }
            other => self.as_now(other),
        }
    }

    fn only_loads(&self, device: &Device, global: u8) -> bool {
        let index = usize::from(global).wrapping_sub(1);
        let profile = self.config.play.profiles.profiles.get(index);
        profile.is_some_and(|profile| {
            profile.actions.iter().all(|deed| match deed {
                Deed::DeviceProfile { serial, .. } => {
                    serial.is_empty() || *serial == device.info.serial
                }
                Deed::ShowPage { .. } | Deed::DesktopPage { .. } => true,
                Deed::Press { .. } | Deed::GlobalProfile { .. } => false,
            })
        })
    }

    pub(super) fn loaded_by(&self, device: &Device, global: u8) -> Option<u8> {
        let index = usize::from(global).checked_sub(1)?;
        let profile = self.config.play.profiles.profiles.get(index)?;
        profile.actions.iter().find_map(|deed| match deed {
            Deed::DeviceProfile { profile, serial }
                if serial.is_empty() || *serial == device.info.serial =>
            {
                Some(*profile)
            }
            _ => None,
        })
    }

    fn as_now(&self, request: &Request) -> Option<Request> {
        let device = self.device.as_ref();
        Some(match request {
            Request::SetSettings { changes } => {
                let settings = &device?.settings;
                let before = |change: &SettingChange| {
                    let setting: Setting = change.name.parse().ok()?;
                    Some((setting, settings.get(setting)))
                };
                changes_of(&changes.iter().map(before).collect::<Option<Vec<_>>>()?)
            }
            Request::RenameProfile { profile, .. } => Request::RenameProfile {
                profile: *profile,
                name: device?.profiles.name(*profile),
            },
            Request::SetName { slot, name } => {
                let named: NameSlot = slot.parse().ok()?;
                let before = device?.names.get(named);
                let marks_a_pump = is_pump(None, &before) != is_pump(None, name);
                if matches!(named, NameSlot::Fan(_)) && marks_a_pump {
                    return None;
                }
                Request::SetName {
                    name: before,
                    slot: slot.clone(),
                }
            }
            Request::SetOverride { fan, .. } => Request::SetOverride {
                fan: *fan,
                settings: {
                    let index = usize::from(*fan).checked_sub(1)?;
                    let overrides = &self.config.play.overrides;
                    overrides.get(index).cloned().unwrap_or_default()
                },
                confirmed: false,
            },
            Request::SetInput { id, .. } | Request::PressControl { input: id, .. } => {
                let inputs = &self.config.play.inputs;
                let index = inputs.iter().position(|input| input.id == *id)?;
                Request::SetInput {
                    id: id.clone(),
                    value: self.input_values[index],
                }
            }
            Request::SetGlobalProfiles { .. } => Request::SetGlobalProfiles {
                profiles: self.config.play.profiles.clone(),
            },
            _ => return None,
        })
    }
}
