//! The IDs under which the readings of output actions and hotkeys are logged,
//! charted and compared. One that was deleted is never given out again.

use std::collections::HashSet;

use coldplate_ipc::hex;
use coldplate_ipc::play::is_id;
use coldplate_ipc::{Hotkey, OutputAction};

use crate::session::older_window::as_seen;

fn new_id(taken: &mut HashSet<String>) -> String {
    loop {
        let id = format!("{:016x}", crate::net::random_number());
        if taken.insert(id.clone()) {
            return id;
        }
    }
}

/// Without a random part, so that it stays the same until the file is saved.
fn first_id(taken: &mut HashSet<String>, index: usize, name: &str) -> String {
    let key = format!("{index}:{name}");
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, key.as_bytes());
    let id = hex::encode(&hash.as_ref()[..8]);
    if taken.insert(id.clone()) {
        id
    } else {
        new_id(taken)
    }
}

fn pin<'a>(ids: impl Iterator<Item = (&'a mut String, &'a str)>) {
    let mut ids: Vec<_> = ids.collect();
    let mut taken = HashSet::new();
    for (id, _) in &mut ids {
        if !is_id(id) || !taken.insert(id.clone()) {
            id.clear();
        }
    }
    for (index, (id, name)) in ids.into_iter().enumerate() {
        if id.is_empty() {
            *id = first_id(&mut taken, index, name);
        }
    }
}

/// Gives those of a file from an older version their IDs.
pub fn pin_all(actions: &mut [OutputAction], hotkeys: &mut [Hotkey]) {
    pin(actions
        .iter_mut()
        .map(|action| (&mut action.id, action.name.as_str())));
    pin(hotkeys
        .iter_mut()
        .map(|hotkey| (&mut hotkey.reading, hotkey.name.as_str())));
}

fn settle<'a>(ids: impl Iterator<Item = &'a mut String>, stored: impl Iterator<Item = String>) {
    let ids: Vec<_> = ids.collect();
    let mut used = HashSet::new();
    let mut taken: HashSet<_> = ids.iter().map(|id| (**id).clone()).chain(stored).collect();
    for id in ids {
        if !is_id(id) || !used.insert(id.clone()) {
            *id = new_id(&mut taken);
        }
    }
}

/// A window that knows the IDs sends none only with a new action.
pub fn settle_actions(sent: &mut [OutputAction], stored: &[OutputAction], too_old: bool) {
    if too_old {
        restore(sent, stored);
    }
    settle(
        sent.iter_mut().map(|action| &mut action.id),
        stored.iter().map(|action| action.id.clone()),
    );
}

type SameAction = dyn Fn(usize, &OutputAction, usize, &OutputAction) -> bool;

/// An older window sends the whole list back without the IDs.
fn restore(sent: &mut [OutputAction], stored: &[OutputAction]) {
    let same_length = sent.len() == stored.len();
    let mut left: Vec<_> = stored.iter().enumerate().collect();
    let ways: [&SameAction; 3] = [
        &|_, new, _, old| as_seen(new) == as_seen(old),
        &|_, new, _, old| new.name == old.name,
        &|at, _, before, _| same_length && at == before,
    ];
    for same in ways {
        for (at, new) in sent.iter_mut().enumerate() {
            if !new.id.is_empty() {
                continue;
            }
            let known = left
                .iter()
                .position(|(before, old)| same(at, new, *before, old));
            if let Some(known) = known {
                new.id.clone_from(&left.remove(known).1.id);
            }
        }
    }
}

/// To be called before changed keys give a hotkey a new ID. An older window
/// sends those IDs, but not the ones of the readings.
pub fn settle_hotkeys(sent: &mut [Hotkey], stored: &[Hotkey]) {
    let mut left: Vec<_> = stored.iter().collect();
    left.retain(|old| sent.iter().all(|new| new.reading != old.reading));
    for new in sent.iter_mut().filter(|new| new.reading.is_empty()) {
        let known = |old: &&Hotkey| !new.id.is_empty() && old.id == new.id;
        if let Some(known) = left.iter().position(known) {
            new.reading.clone_from(&left.remove(known).reading);
        }
    }
    settle(
        sent.iter_mut().map(|hotkey| &mut hotkey.reading),
        stored.iter().map(|hotkey| hotkey.reading.clone()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(id: &str, name: &str) -> OutputAction {
        serde_json::from_value(serde_json::json!({ "id": id, "name": name })).unwrap()
    }

    fn hotkey(id: &str, reading: &str, name: &str) -> Hotkey {
        Hotkey {
            id: id.into(),
            reading: reading.into(),
            name: name.into(),
            keys: String::new(),
            actions: Vec::new(),
        }
    }

    fn ids(actions: &[OutputAction]) -> Vec<String> {
        actions.iter().map(|action| action.id.clone()).collect()
    }

    #[test]
    fn a_file_gets_the_same_different_ids_each_time_and_keeps_the_ones_it_has() {
        let old = || vec![action("", "A"), action("mine", "B"), action("mine", "B")];
        let (mut first, mut again) = (old(), old());
        pin_all(&mut first, &mut []);
        pin_all(&mut again, &mut []);
        assert_eq!(first, again);
        let ids = ids(&first);
        assert_eq!(ids[1], "mine");
        assert!(ids.iter().all(|id| is_id(id)));
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 3);
    }

    #[test]
    fn a_new_action_never_takes_the_id_of_a_deleted_one() {
        let stored = [action("one", "Output 1")];
        let mut sent = [action("", "Output 1")];
        settle_actions(&mut sent, &stored, false);
        assert!(is_id(&sent[0].id) && sent[0].id != "one");
        let mut copied = [action("one", "Output 1"), action("one", "Output 1")];
        settle_actions(&mut copied, &stored, false);
        assert_eq!(copied[0].id, "one");
        assert!(is_id(&copied[1].id) && copied[1].id != "one");
    }

    #[test]
    fn a_list_from_an_older_window_gets_its_ids_back() {
        let stored = [action("a", "A"), action("b", "B"), action("c", "C")];
        let mut sent = [action("", "A"), action("", "Renamed"), action("", "C")];
        sent[2].delay = 5;
        settle_actions(&mut sent, &stored, true);
        assert_eq!(ids(&sent), ["a", "b", "c"]);
        let mut fewer = [action("", "A"), action("", "C")];
        settle_actions(&mut fewer, &stored, true);
        assert_eq!(ids(&fewer), ["a", "c"]);
        let mut more = stored.clone().map(|kept| action("", &kept.name)).to_vec();
        more.push(action("", "New"));
        settle_actions(&mut more, &stored, true);
        assert_eq!(ids(&more)[..3], ["a", "b", "c"]);
        assert!(!["a", "b", "c", ""].contains(&more[3].id.as_str()));
    }

    #[test]
    fn a_hotkey_keeps_its_reading_with_other_keys_and_a_copy_gets_its_own() {
        let stored = [hotkey("hk", "r", "Boost")];
        let mut older = [hotkey("hk", "", "Faster"), hotkey("", "", "Boost")];
        settle_hotkeys(&mut older, &stored);
        assert_eq!(older[0].reading, "r");
        assert!(is_id(&older[1].reading) && older[1].reading != "r");
        let mut newer = [hotkey("hk", "", "Copy"), hotkey("new", "r", "Boost")];
        settle_hotkeys(&mut newer, &stored);
        assert_eq!(newer[1].reading, "r");
        assert!(is_id(&newer[0].reading) && newer[0].reading != "r");
    }
}
