use coldplate_ipc::i18n::{tr, tr_static, trf};
use coldplate_ipc::pumps::Automated;
use coldplate_ipc::{Action, Deed, GlobalProfile, GlobalProfiles, OutputAction, Request, WhenNone};
use slint::ComponentHandle;

use super::super::data::Deletion;
use super::super::props::{
    colour_row, icon_chosen, icon_row, note_row, picker_row, same, splice_props, switch_row,
};
use super::super::{Awaiting, Controller, sync, sync_props};
use super::deeds::change_deeds;
use crate::pages::palette::Colour;
use crate::{Play, ProfileRow};

impl Controller {
    fn selected_profile(&self) -> usize {
        self.window
            .upgrade()
            .and_then(|window| usize::try_from(window.global::<Play>().get_selected_profile()).ok())
            .unwrap_or(0)
            .min(self.play.profiles.profiles.len().saturating_sub(1))
    }

    pub(in crate::controller) fn refresh_profiles_page(&mut self) {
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
                    icon: super::super::play::outline(&profile.icon).into(),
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

        let names: Vec<&str> = profiles
            .profiles
            .iter()
            .map(|profile| profile.name.as_str())
            .collect();
        let selected = self.selected_profile();
        if let Some(profile) = profiles.profiles.get(selected) {
            let icon = icon_row("icon", &tr("Icon"), &profile.icon);
            if !same(&icon, &play.get_profile_icon()) {
                play.set_profile_icon(icon);
            }
            let colour = Colour::rgb(profile.colour_at(selected));
            let colour = self.play.profile_colour.unwrap_or(colour);
            let mut colour = colour_row("colour", &tr("Colour"), colour);
            colour.on = true;
            if !same(&colour, &play.get_profile_colour()) {
                play.set_profile_colour(colour);
            }
            sync(&self.play.profile_deeds, self.deed_tiles(&profile.actions));
        }
        play.set_can_add_profile(names.len() < GlobalProfiles::MOST);
        sync_props(
            &self.play.profile_settings,
            vec![
                switch_row(
                    "tray",
                    &tr("List the profiles in the tray menu"),
                    profiles.tray,
                ),
                switch_row(
                    "restore",
                    &tr("Start with the profile last chosen by hand"),
                    profiles.restore,
                ),
                picker_row(
                    "default",
                    &tr("Default profile"),
                    &names,
                    usize::from(profiles.default_or_first()) - 1,
                ),
                note_row(&tr(
                    "The default profile is loaded when the service starts and, while the rules switch profiles, \
                     whenever none of them holds, unless they are set to keep the active one. With the switch \
                     above, the start loads the profile last chosen by hand instead; while the rules switch \
                     profiles, they choose it from the start.",
                )),
            ],
        );

        let mut rules = vec![
            note_row(&tr(
                "The first rule in the list whose conditions all hold decides which profile is loaded; when none \
                 does, the choice below decides. Green marks a rule that holds now, red one that does \
                 not. A rule without either was not looked at.",
            )),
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
        ];
        let octo = self
            .device
            .as_ref()
            .map(|device| device.serial.as_str())
            .filter(|serial| !serial.is_empty());
        if profiles.default_leaves_settings(octo) {
            let name = &names[usize::from(profiles.default_or_first()) - 1];
            // i18n: a note under "When no rule holds"; {0} is the name of the default global profile
            rules.push(note_row(&trf(
                "“{0}” loads no device profile on this OCTO. When no rule holds, the OCTO keeps the settings it \
                 has, even if the water gets warmer. To change that, choose “{0}” above and add an action that \
                 loads the device profile with your usual settings. It runs the next time “{0}” is loaded. To \
                 change the fans now, choose a profile on the OCTO's Profiles page.",
                &[name],
            )));
        }
        splice_props(&self.play.rule_settings, rules);
        self.show_rules();
    }

    fn profile_users(&self, number: u8) -> Vec<String> {
        let rules = self.play.profiles.rules.iter().enumerate();
        let rules = rules
            .filter(|(_, rule)| rule.profile == number)
            // i18n: something that needs what is about to be deleted; {0} is the place of a rule in the list
            .map(|(index, _)| trf("rule {0}", &[&(index + 1)]));
        let loads =
            |deed: &Deed| matches!(deed, Deed::GlobalProfile { profile } if *profile == number);
        let hotkeys = self.play.hotkeys.iter();
        let hotkeys = hotkeys
            .filter(|hotkey| hotkey.actions.iter().any(loads))
            // i18n: something that needs what is about to be deleted; {0} is the name of a hotkey
            .map(|hotkey| trf("hotkey {0}", &[&hotkey.name]));
        rules.chain(hotkeys).collect()
    }

    fn profile_question(&self, number: u8, name: &str) -> Option<String> {
        let switching = |uses: &Automated| {
            let switches = |action: &&OutputAction| matches!(action.action, Action::SwitchProfile { profile } if profile == number);
            let actions = uses.worked.actions.iter().filter(switches);
            let actions = actions.map(|action| action.name.clone()).collect();
            (uses.needing_profile(number), actions)
        };
        let question = self.still_needed(name, switching, self.profile_users(number))?;
        // i18n: follows the question whether to delete a global profile
        let loss = tr(
            "Its rules are deleted with it. Hotkeys and output actions stay but no longer load it.",
        );
        Some(format!("{question}\n\n{loss}"))
    }

    pub(super) fn send_profiles(&mut self) {
        let profiles = self.play.profiles.clone();
        self.send(Request::SetGlobalProfiles { profiles }, Awaiting::Play);
        self.refresh_profiles_page();
    }

    pub(in crate::controller) fn switch_global(&mut self, profile: i32) {
        if self.play.profiles.automatic {
            return;
        }
        if let Ok(profile) = u8::try_from(profile) {
            let again = profile == self.play.active_profile;
            let ask = true;
            self.send(
                Request::SwitchGlobalProfile {
                    profile,
                    again,
                    ask,
                },
                Awaiting::GlobalProfile(again),
            );
        }
    }

    pub(in crate::controller) fn set_profile_setting(&mut self, key: &str, text: &str) {
        let selected = self.selected_profile();
        let choice = text.trim().parse::<usize>().ok();
        let profiles = &mut self.play.profiles;
        let count = profiles.profiles.len();
        match key {
            "colour-open" => {
                self.play.profile_colour = None;
                return self.refresh_profiles_page();
            }
            "colour" => {
                self.play.profile_colour = Colour::parse(text);
                return self.refresh_profiles_page();
            }
            "colour-keep" => {
                let Some(colour) = self.play.profile_colour.take() else {
                    return;
                };
                let Some(profile) = profiles.profiles.get_mut(selected) else {
                    return;
                };
                profile.colour = Some(
                    u32::from(colour.red()) << 16
                        | u32::from(colour.green()) << 8
                        | u32::from(colour.blue()),
                );
            }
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
                    // Profiles without a colour of their own keep the one of their place.
                    colour: (count == 4).then_some(0x1F_8FCF),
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
                let number = selected as u8 + 1;
                let name = profiles.profiles[selected].name.clone();
                if text.is_empty() {
                    if let Some(question) = self.profile_question(number, &name) {
                        return self.ask_to_delete(Deletion::Profile(name), &question);
                    }
                } else if text != name {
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
                    _ => {
                        if !change_deeds(&mut profile.actions, key, text, &self.play.deeds_listed) {
                            return;
                        }
                    }
                }
            }
        }
        self.send_profiles();
    }
}
