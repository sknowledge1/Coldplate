use coldplate_ipc::i18n::{tr, tr_static, trf, trn};
use coldplate_ipc::pumps::Automated;
use coldplate_ipc::{Deed, Hotkey, Request};
use slint::ComponentHandle;

use super::super::data::Deletion;
use super::super::props::{
    button_row, heading_row, note_row, picker_row, splice_props, switch_row, sync_rows, text_row,
};
use super::super::{Awaiting, Controller, sync_props};
use super::deeds::{change_deeds, same_tiles, tiles_model};
use super::login::own_command;
use crate::{HotkeyCard, Play};

const NUMBER_PAD: [(&str, &str); 6] = [
    ("KP_MULTIPLY", "\u{d7}"),
    ("KP_ADD", "+"),
    ("KP_SEPARATOR", ","),
    ("KP_SUBTRACT", "\u{2212}"),
    ("KP_DECIMAL", "."),
    ("KP_DIVIDE", "/"),
];

pub struct HotkeyDraft {
    before: Option<Hotkey>,
    hotkey: Hotkey,
}

fn hotkey_keys() -> Vec<String> {
    let mut keys: Vec<String> = (1..=24).map(|number| format!("F{number}")).collect();
    keys.extend(('1'..='9').map(String::from));
    keys.push("0".to_string());
    keys.extend((0..=9).map(|number| format!("KP_{number}")));
    keys.extend(NUMBER_PAD.map(|(key, _)| key.to_string()));
    keys.extend(["LEFT", "UP", "RIGHT", "DOWN"].map(String::from));
    keys.extend(('A'..='Z').map(String::from));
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
            "PAUSE",
            "PRINT",
        ]
        .map(String::from),
    );
    keys
}

fn key_name(key: &str) -> String {
    match key.strip_prefix("KP_") {
        Some(pad) => {
            let sign = NUMBER_PAD.iter().find(|(known, _)| *known == key);
            // i18n: a key of the number pad; {0} is its digit or sign
            trf("Number pad {0}", &[&sign.map_or(pad, |(_, sign)| sign)])
        }
        None => key.to_string(),
    }
}

fn modifier_names() -> [&'static str; 4] {
    [
        // i18n: a key held with another key, as a keyboard names it
        tr_static("Super"),
        // i18n: a key held with another key, as a keyboard names it
        tr_static("Alt"),
        // i18n: a key held with another key, as a keyboard names it
        tr_static("Shift"),
        // i18n: a key held with another key, as a keyboard names it
        tr_static("Ctrl"),
    ]
}

fn keys_text(hotkey: &Hotkey) -> String {
    let (held, on) = hotkey.parts();
    let names = modifier_names().into_iter().zip(held);
    let mut parts: Vec<String> = names
        .filter(|(_, held)| *held)
        .map(|(name, _)| name.to_string())
        .collect();
    if !on.is_empty() {
        parts.push(key_name(&on));
    }
    parts.join(" + ")
}

fn new_hotkey(hotkeys: &[Hotkey]) -> Hotkey {
    let mut hotkey = Hotkey {
        reading: String::new(),
        id: String::new(),
        name: String::new(),
        keys: String::new(),
        actions: Vec::new(),
    };
    for number in 1..=24 {
        hotkey.keys = Hotkey::keys_of([false, true, false, false], &format!("F{number}"));
        hotkey.name = keys_text(&hotkey);
        let parts = hotkey.parts();
        if hotkeys
            .iter()
            .all(|other| other.parts() != parts && other.name != hotkey.name)
        {
            break;
        }
    }
    hotkey
}

impl Controller {
    fn hotkey_card(&self, index: usize, hotkey: &Hotkey) -> HotkeyCard {
        let locked = hotkey.loads_device_profile();
        let keys = keys_text(hotkey);
        let direct = hotkey
            .actions
            .iter()
            .filter(|deed| matches!(deed, Deed::DeviceProfile { .. }))
            .count();
        HotkeyCard {
            name: hotkey.name.as_str().into(),
            keys: if keys.is_empty() {
                // i18n: in place of the keys of a hotkey that has none yet
                tr("No Keys")
            } else {
                keys
            }
            .into(),
            saved: self.play.hotkey_saved(index),
            note: if locked {
                // i18n: shown under a hotkey from an old settings file that loads one of the device's own profiles itself
                tr(
                    "This hotkey comes from an old settings file. Pressing it still loads a device profile. \
                     To edit the hotkey, remove the device profile action first. You cannot add it back. \
                     You can use a global profile to load a device profile instead.",
                )
            } else {
                String::new()
            }
            .into(),
            unlock: if locked {
                // i18n: a button under a hotkey from an old settings file; it takes away the hotkey's actions that load a device profile
                trn(
                    "Remove the Device Profile Action",
                    "Remove the Device Profile Actions",
                    direct,
                    &[],
                )
            } else {
                String::new()
            }
            .into(),
            deeds: tiles_model(self.deed_tiles(&hotkey.actions)),
        }
    }

    pub(in crate::controller) fn refresh_hotkeys(&mut self) {
        let hotkeys = self.play.hotkeys.iter().enumerate();
        let cards = hotkeys
            .map(|(index, hotkey)| self.hotkey_card(index, hotkey))
            .collect();
        sync_rows(&self.play.hotkey_cards, cards, |a, b| {
            a.name == b.name
                && a.keys == b.keys
                && a.saved == b.saved
                && a.note == b.note
                && a.unlock == b.unlock
                && same_tiles(&a.deeds, &b.deeds)
        });
        let own = own_command();
        let mut rows = vec![note_row(&tr(
            "A hotkey does things from anywhere: it loads a global profile, runs the action of an input value \
             or puts an overview page on the desktop. On Linux the desktop owns the keyboard: Coldplate asks it for \
             these key combinations, the desktop asks you to confirm them, and from then on they are the \
             desktop's. Which keys they are on can be changed in its shortcut settings, where they are listed \
             under Coldplate.",
        ))];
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
        splice_props(&self.play.hotkey_settings, rows);
        if let Some(window) = self.window.upgrade() {
            let play = window.global::<Play>();
            play.set_switch_command(format!("{own} --switch-profile").into());
        }
        self.refresh_hotkey_form();
    }

    fn refresh_hotkey_form(&self) {
        let Some(draft) = &self.play.hotkey_draft else {
            return;
        };
        let (held, on) = draft.hotkey.parts();
        let mut rows = vec![
            text_row("name", &tr("Name"), &draft.hotkey.name),
            // i18n: the heading of the switches and the list that make up a hotkey's keys
            heading_row(&tr("Key Combination")),
        ];
        for (modifier, name) in modifier_names().into_iter().enumerate() {
            rows.push(switch_row(&format!("mod{modifier}"), name, held[modifier]));
        }
        let mut keys = hotkey_keys();
        if !on.is_empty() && !keys.contains(&on) {
            keys.push(on.clone());
        }
        let chosen = keys.iter().position(|known| *known == on);
        let names: Vec<String> = keys.iter().map(|key| key_name(key)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        rows.push(picker_row(
            "key",
            // i18n: a key of the keyboard
            &tr("Key"),
            &names,
            chosen.unwrap_or(usize::MAX),
        ));
        sync_props(&self.play.hotkey_form, rows);
    }

    fn show_hotkey_form(&self, open: bool) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_hotkey_open(open);
        }
    }

    pub(in crate::controller) fn open_hotkey(&mut self, index: i32) {
        let before = usize::try_from(index)
            .ok()
            .and_then(|index| self.play.hotkeys.get(index))
            .cloned();
        if before.is_none() && index >= 0
            || before.as_ref().is_some_and(Hotkey::loads_device_profile)
        {
            return;
        }
        let hotkey = before
            .clone()
            .unwrap_or_else(|| new_hotkey(&self.play.hotkeys));
        self.play.hotkey_draft = Some(HotkeyDraft { before, hotkey });
        self.refresh_hotkey_form();
        self.show_hotkey_form(true);
    }

    pub(in crate::controller) fn leave_hotkey(&mut self) {
        self.play.hotkey_draft = None;
        self.show_hotkey_form(false);
    }

    pub(in crate::controller) fn set_hotkey_form(&mut self, key: &str, text: &str) {
        let Some(draft) = &mut self.play.hotkey_draft else {
            return;
        };
        let hotkey = &mut draft.hotkey;
        if key == "name" {
            let name: String = text.trim().chars().take(40).collect();
            if !name.is_empty() {
                hotkey.name = name;
            }
            return self.refresh_hotkey_form();
        }
        let follows = hotkey.name == keys_text(hotkey);
        let (mut held, mut on) = hotkey.parts();
        let modifier = key
            .strip_prefix("mod")
            .and_then(|place| place.parse::<usize>().ok())
            .filter(|place| *place < held.len());
        if let Some(modifier) = modifier {
            held[modifier] = text == "1";
        } else if key == "key" {
            let keys = hotkey_keys();
            if let Some(chosen) = text.trim().parse().ok().and_then(|at: usize| keys.get(at)) {
                on.clone_from(chosen);
            }
        }
        hotkey.keys = Hotkey::keys_of(held, &on);
        if follows {
            hotkey.name = keys_text(hotkey);
        }
        self.refresh_hotkey_form();
    }

    pub(in crate::controller) fn keep_hotkey(&mut self) {
        let Some(HotkeyDraft { before, hotkey }) = self.play.hotkey_draft.take() else {
            return;
        };
        self.show_hotkey_form(false);
        let mut hotkeys = self.play.hotkeys.clone();
        let added = before.is_none();
        match before {
            None => hotkeys.push(hotkey),
            Some(before) => {
                let Some(place) = hotkeys.iter().position(|known| known.id == before.id) else {
                    return self.problem(&tr(
                        "This entry was deleted in another place, so its settings are closed.",
                    ));
                };
                hotkeys[place].name = hotkey.name;
                hotkeys[place].keys = hotkey.keys;
            }
        }
        self.send_hotkeys(hotkeys);
        if added && let Some(window) = self.window.upgrade() {
            let play = window.global::<Play>();
            play.set_hotkeys_added(play.get_hotkeys_added().wrapping_add(1));
        }
    }

    fn send_hotkeys(&mut self, mut hotkeys: Vec<Hotkey>) {
        coldplate_engine::hotkeys::renew_ids(&mut hotkeys, &self.play.hotkeys);
        self.play.hotkeys.clone_from(&hotkeys);
        self.send(Request::SetHotkeys { hotkeys }, Awaiting::Play);
        self.refresh_hotkeys();
    }

    pub(in crate::controller) fn set_hotkey_setting(&mut self, key: &str, text: &str) {
        if key == "hotkey-bind" {
            self.send(Request::BindHotkeys, Awaiting::Other);
            return;
        }
        let Some((index, what)) = key
            .strip_prefix("hotkey")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(index, what)| Some((index.parse::<usize>().ok()?, what)))
        else {
            return;
        };
        let mut hotkeys = self.play.hotkeys.clone();
        let Some(hotkey) = hotkeys.get_mut(index) else {
            return;
        };
        let locked = hotkey.loads_device_profile();
        match what {
            "test" => {
                let hotkey = if hotkey.id.is_empty() {
                    hotkey.name.clone()
                } else {
                    hotkey.id.clone()
                };
                self.send(Request::PressHotkey { hotkey }, Awaiting::Other);
                return;
            }
            "remove" => {
                let (host, reading) = (hotkey.host_id(), hotkey.reading.clone());
                let needing = |uses: &Automated| uses.needing_value(&host);
                match self.still_needed(&hotkey.name, needing, Vec::new()) {
                    Some(question) => self.ask_to_delete(Deletion::Hotkey(reading), &question),
                    None => {
                        hotkeys.remove(index);
                        self.send_hotkeys(hotkeys);
                    }
                }
                return;
            }
            "direct" if locked => {
                let direct = |deed: &Deed| matches!(deed, Deed::DeviceProfile { .. });
                hotkey.actions.retain(|deed| !direct(deed));
            }
            _ if locked => return,
            _ => {
                if !change_deeds(&mut hotkey.actions, what, text, &self.play.deeds_listed) {
                    return;
                }
            }
        }
        self.send_hotkeys(hotkeys);
    }

    pub(in crate::controller) fn drop_hotkey(&mut self, reading: &str) {
        let mut hotkeys = self.play.hotkeys.clone();
        hotkeys.retain(|hotkey| hotkey.reading != reading);
        self.send_hotkeys(hotkeys);
    }
}
