use coldplate_ipc::i18n::{tr, tr_static, trf};
use coldplate_ipc::pumps::Automated;
use coldplate_ipc::{Compare, GlobalProfile, GlobalProfiles, Request, RuleCondition, WhenNone};
use slint::ComponentHandle;

use super::super::data::Deletion;
use super::super::props::{
    button_row, colour_row, heading_row, icon_chosen, icon_row, marked_heading_row, note_row,
    number_row, picker_row, switch_row, text_row,
};
use super::super::{Awaiting, Controller, sync, sync_props};
use super::deeds::{change_deeds, deed_rows};
use super::rules::{clock_text, days_text, inner, presets_row};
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
        if let Some(window) = self.window.upgrade() {
            window
                .global::<Play>()
                .set_can_add_profile(profiles.profiles.len() < GlobalProfiles::MOST);
        }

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
        rules.extend([
            note_row(&tr(
                "The first rule in the list whose conditions all hold decides which profile is loaded; when none \
                 does, the choice above decides. A green dot marks a rule that holds now, a red one a rule that \
                 does not, and no dot a rule that was not looked at.",
            )),
        ]);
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

    fn send_profiles_soon(&mut self) {
        let window = self.window.clone();
        self.play.profiles_pause.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(200),
            move || {
                if let Some(window) = window.upgrade() {
                    window
                        .global::<Play>()
                        .invoke_set_profile_setting("save".into(), "".into());
                }
            },
        );
        self.refresh_profiles_page();
    }

    pub(super) fn send_profiles(&mut self) {
        self.play.profiles_pause.stop();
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
        let offered = self.deeds_offered(false);
        let profiles = &mut self.play.profiles;
        let count = profiles.profiles.len();
        match key {
            "save" => {}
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
                let number = selected as u8 + 1;
                let name = profiles.profiles[selected].name.clone();
                let needing = |uses: &Automated| (uses.needing_profile(number), Vec::new());
                if text.is_empty() {
                    if let Some(question) = self.still_needed(&name, needing) {
                        return self.ask_to_delete(Deletion::Profile(name), &question);
                    }
                } else if text != name {
                    return;
                }
                if self.play.profiles_pause.running() {
                    self.send_profiles();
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
                        self.send_profiles_soon();
                        return;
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
}
