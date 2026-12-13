use coldplate_ipc::i18n::{tr, tr_static, trf};
use coldplate_ipc::{Hotkey, Request};
use slint::ComponentHandle;

use super::super::data::free_id;
use super::super::props::{button_row, heading_row, note_row, picker_row, switch_row, text_row};
use super::super::{Awaiting, Controller, sync_props};
use super::deeds::{change_deeds, deed_rows};
use super::login::own_command;
use crate::Play;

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
            rows.push(button_row(
                &key("test"),
                &tr("Test: Do What This Hotkey Does"),
            ));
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

    pub(in crate::controller) fn set_hotkey_setting(&mut self, key: &str, text: &str) {
        if key == "hotkey-bind" {
            self.send(Request::BindHotkeys, Awaiting::Other);
            return;
        }
        let offered = self.deeds_offered(true);
        let hotkeys = &mut self.play.hotkeys;
        if key == "hotkey-add" {
            let taken: Vec<&str> = hotkeys.iter().map(|hotkey| hotkey.id.as_str()).collect();
            let id = (1..)
                .map(|number| format!("hotkey-{number}"))
                .find(|id| !taken.contains(&id.as_str()))
                .unwrap_or_else(|| free_id("hotkey", &taken));
            let number = hotkeys.len() + 1;
            hotkeys.push(Hotkey {
                id,
                // i18n: the name a new hotkey starts with; {0} is a number
                name: trf("Hotkey {0}", &[&number]),
                keys: format!("CTRL+ALT+{}", number % 10),
                actions: Vec::new(),
            });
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
        let hotkeys = self.play.hotkeys.clone();
        self.send(Request::SetHotkeys { hotkeys }, Awaiting::Play);
        self.refresh_hotkeys();
    }
}
