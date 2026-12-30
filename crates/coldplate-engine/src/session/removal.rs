use coldplate_device::octo::parse_serial;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Action, Category, Deed, Event, OctoRemoval, hex};

use super::{Outcome, Session};
use crate::profiles::{PROFILE_COUNT, ProfileStore};

pub(crate) fn octo_still_here() -> String {
    tr(
        "This OCTO is connected, or a connected OCTO does not report which one it is. Unplug it before you remove it. Nothing was deleted.",
    )
}

fn loads(deed: &Deed, octo: &str) -> bool {
    matches!(deed, Deed::DeviceProfile { serial, .. } if serial == octo)
}

impl Session {
    fn octo_here(&self, serial: &str) -> bool {
        self.device
            .as_ref()
            .is_some_and(|device| device.info.serial == serial)
            || self.seen.iter().any(|seen| {
                seen.product == coldplate_proto::octo::USB_PRODUCT_ID
                    && (seen.serial == serial || seen.serial.is_empty())
            })
    }

    fn octo_removal(&self, serial: &str) -> OctoRemoval {
        let play = &self.config.play;
        let store = ProfileStore::new(&self.folders.profiles, serial);
        let saved: Vec<_> = (1..=PROFILE_COUNT)
            .map(|profile| {
                let report = store.load(profile).map_err(|error| error.to_string());
                (report, store.name(profile))
            })
            .collect();
        let profiles = (1..=PROFILE_COUNT)
            .zip(&saved)
            .filter(|(_, (report, name))| *report != Ok(None) || !name.is_empty())
            .map(|(number, (_, name))| match name.as_str() {
                // i18n: {0} is the number of a device profile without a name
                "" => trf("Profile {0}", &[&number]),
                name => name.to_owned(),
            })
            .collect();
        let loading: Vec<u8> = (1..)
            .zip(&play.profiles.profiles)
            .filter(|(_, profile)| profile.actions.iter().any(|deed| loads(deed, serial)))
            .map(|(number, _)| number)
            .collect();
        let used = |number: &u8| {
            play.profiles.automatic
                && (play.profiles.default_or_first() == *number
                    || play
                        .profiles
                        .rules
                        .iter()
                        .any(|rule| rule.profile == *number))
        };
        let pumps = match self.config.pump_marks.get(serial) {
            Some(marks) if loading.iter().any(used) => marks
                .iter()
                .filter(|(_, pump)| **pump)
                .map(|(output, _)| *output)
                .collect(),
            _ => Vec::new(),
        };
        let actions = play
            .actions
            .iter()
            .filter(|one| {
                one.active
                    && matches!(one.category, Category::Warning | Category::Error)
                    && matches!(one.action, Action::SwitchProfile { profile }
                        if loading.contains(&profile))
            })
            .map(|one| one.name.clone())
            .collect();
        let named = |number: u8| {
            let name = &play.profiles.profiles[usize::from(number) - 1].name;
            if name.is_empty() {
                trf("Profile {0}", &[&number])
            } else {
                name.clone()
            }
        };
        let granted = self.access_in(&self.config).map(|access| &access.profiles);
        let mut removal = OctoRemoval {
            serial: serial.to_owned(),
            description: self
                .config
                .descriptions
                .get(serial)
                .cloned()
                .unwrap_or_default(),
            profiles,
            global_profiles: loading.iter().copied().map(named).collect(),
            home_assistant: loading
                .iter()
                .copied()
                .filter(|number| granted.is_some_and(|granted| granted.contains(number)))
                .map(named)
                .collect(),
            hotkeys: play
                .hotkeys
                .iter()
                .filter(|hotkey| hotkey.actions.iter().any(|deed| loads(deed, serial)))
                .map(|hotkey| hotkey.name.clone())
                .collect(),
            pumps,
            actions,
            review: String::new(),
        };
        let own = |deeds: &[Deed]| -> Vec<(usize, Deed)> {
            let deeds = deeds.iter().cloned().enumerate();
            deeds.filter(|(_, deed)| loads(deed, serial)).collect()
        };
        let profiles = play.profiles.profiles.iter();
        let deeds: Vec<_> = profiles
            .map(|profile| own(&profile.actions))
            .chain(play.hotkeys.iter().map(|hotkey| own(&hotkey.actions)))
            .collect();
        let bytes = serde_json::to_vec(&(&removal, &saved, &loading, &deeds)).unwrap_or_default();
        let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &bytes);
        removal.review = hex::encode(&hash.as_ref()[..16]);
        removal
    }

    pub(super) fn remove_octo(&mut self, serial: &str, review: Option<&str>) -> Outcome {
        if let Err(message) = parse_serial(serial) {
            return Outcome::failed(message);
        }
        if self.octo_here(serial) {
            return Outcome::failed(octo_still_here());
        }
        if self.can_release_octo(serial).is_err() {
            return Outcome::failed(tr(
                "This OCTO has a change that is not saved yet, or an alarm that Coldplate has to switch back on. Plug it in so that Coldplate can finish, then remove it. Nothing was deleted.",
            ));
        }
        let removal = self.octo_removal(serial);
        let Some(review) = review else {
            return Outcome {
                broadcast: Vec::new(),
                reply: vec![
                    Event::OctoRemoval {
                        removal: Box::new(removal),
                    },
                    Event::Done,
                ],
            };
        };
        if review != removal.review {
            return Outcome::failed(tr(
                "What is stored for this OCTO has changed since the question. Nothing was deleted. Remove it again.",
            ));
        }
        let mut changed = self.config.clone();
        changed.descriptions.remove(serial);
        for profile in &mut changed.play.profiles.profiles {
            profile.actions.retain(|deed| !loads(deed, serial));
        }
        for hotkey in &mut changed.play.hotkeys {
            hotkey.actions.retain(|deed| !loads(deed, serial));
        }
        let rounds = self.runtime.rounds_from();
        if let Err(message) = self.commit_play(changed) {
            return Outcome::failed(message);
        }
        self.runtime.go_on_from(rounds);
        self.pending_profiles.remove(serial);
        let mut outcome = Outcome::done(vec![
            self.global_profiles_event(),
            self.hotkeys_event(),
            self.home_assistant_event(),
        ]);
        let removed = ProfileStore::new(&self.folders.profiles, serial)
            .remove()
            .and_then(|()| super::last::Last::remove(&self.folders, serial));
        if let Err(error) = removed {
            // i18n: {0} says what went wrong
            let message = trf(
                "The description and the actions of this OCTO are deleted, but not all of its device profiles: {0}",
                &[&error],
            );
            self.note(&message);
            outcome.reply = vec![Event::Failed { message }];
        } else {
            // i18n: a line of the event log; {0} is a serial number
            self.note(&trf("The OCTO {0} was removed from Coldplate.", &[&serial]));
        }
        outcome
    }
}
