use coldplate_ipc::i18n::{tr, tr_static, trf, trn};
use coldplate_ipc::{Deed, Hotkey, Request};
use slint::ComponentHandle;

use super::super::props::{button_row, heading_row, note_row, picker_row, switch_row, text_row};
use super::super::{Awaiting, Controller, sync_props};
use super::deeds::{change_deeds, deed_rows, deed_words};
use super::login::own_command;
use crate::{Play, PropRow};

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

impl Controller {
    pub(in crate::controller) fn refresh_hotkeys(&mut self) {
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
        if !self.play.hotkeys.is_empty() {
            rows.push(heading_row(""));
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
            let play = window.global::<Play>();
            play.set_hotkey_count(self.play.hotkeys.len() as i32);
            play.set_switch_command(format!("{own} --switch-profile").into());
        }
    }

    pub(in crate::controller) fn set_hotkey_setting(&mut self, key: &str, text: &str) {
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
        if key == "hotkey-add"
            && let Some(window) = self.window.upgrade()
        {
            let play = window.global::<Play>();
            play.set_hotkeys_added(play.get_hotkeys_added().wrapping_add(1));
        }
    }
}
