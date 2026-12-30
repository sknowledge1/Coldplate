//! The IDs under which the readings of output actions and hotkeys are logged,
//! charted and compared. One that was deleted is never given out again.

use std::collections::HashSet;

use coldplate_ipc::hex;
use coldplate_ipc::play::is_id;
use coldplate_ipc::{Action, Hotkey, OutputAction};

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
/// It depends on the whole list: an older version saves no IDs, and once anything
/// was changed there, an ID used before must fit none rather than another.
fn first_id(taken: &mut HashSet<String>, index: usize, list: &str) -> String {
    let key = format!("{index}:{list}");
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, key.as_bytes());
    let id = hex::encode(&hash.as_ref()[..8]);
    if taken.insert(id.clone()) {
        id
    } else {
        new_id(taken)
    }
}

fn pin<T: serde::Serialize>(entries: &mut [T], id: impl Fn(&mut T) -> &mut String) {
    let mut taken = HashSet::new();
    for entry in &mut *entries {
        let id = id(entry);
        if !is_id(id) || !taken.insert(id.clone()) {
            id.clear();
        }
    }
    let list = serde_json::to_string(entries).unwrap_or_default();
    for (index, entry) in entries.iter_mut().enumerate() {
        let id = id(entry);
        if id.is_empty() {
            *id = first_id(&mut taken, index, &list);
        }
    }
}

/// Gives those of a file from an older version their IDs.
pub fn pin_all(actions: &mut [OutputAction], hotkeys: &mut [Hotkey]) {
    pin(actions, |action| &mut action.id);
    pin(hotkeys, |hotkey| &mut hotkey.reading);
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

/// Finds in `stored` what an older window sent back without its ID. Better
/// none than a wrong one: a new entry must not get the readings of a deleted one.
fn recognise<T>(
    sent: &[T],
    stored: &[T],
    same: impl Fn(&T, &T) -> bool,
    name: impl Fn(&T) -> &str,
    renamed: impl Fn(&T, &T) -> bool,
) -> Vec<Option<usize>> {
    let mut found = vec![None; sent.len()];
    for (at, new) in sent.iter().enumerate() {
        let olds: Vec<_> = (0..stored.len())
            .filter(|&old| same(new, &stored[old]))
            .collect();
        let twins: Vec<_> = (0..sent.len())
            .filter(|&twin| same(&sent[twin], new))
            .collect();
        if olds.len() == twins.len() {
            let turn = twins.iter().position(|&twin| twin == at);
            found[at] = turn.map(|turn| olds[turn]);
        }
    }
    for (at, new) in sent.iter().enumerate() {
        let once = |list: &[T]| list.iter().filter(|one| name(one) == name(new)).count() == 1;
        if found[at].is_none() && once(sent) && once(stored) {
            let old = stored.iter().position(|old| name(old) == name(new));
            found[at] = old.filter(|old| !found.contains(&Some(*old)));
        }
    }
    let mut open = (0..sent.len()).filter(|&at| found[at].is_none());
    if let (Some(at), None) = (open.next(), open.next())
        && sent.len() == stored.len()
        && !found.contains(&Some(at))
        && renamed(&sent[at], &stored[at])
    {
        found[at] = Some(at);
    }
    found
}

/// An older window sends the whole list back without the IDs.
fn restore(sent: &mut [OutputAction], stored: &[OutputAction]) {
    let seen = |action: &OutputAction| as_seen(action);
    let renamed = |new: &OutputAction, old: &OutputAction| {
        let untouched = matches!(old.action, Action::None) && old.graph.sources().next().is_none();
        let mut old = old.clone();
        old.name.clone_from(&new.name);
        !untouched && seen(new) == seen(&old)
    };
    let same = |new: &OutputAction, old: &OutputAction| seen(new) == seen(old);
    let found = recognise(sent, stored, same, |action| &action.name, renamed);
    for (new, old) in sent.iter_mut().zip(found) {
        if let (true, Some(old)) = (new.id.is_empty(), old) {
            new.id.clone_from(&stored[old].id);
        }
    }
}

/// To be called before changed keys give a hotkey a new ID. An older window
/// sends no reading IDs, and with other keys a new ID already.
pub fn settle_hotkeys(sent: &mut [Hotkey], stored: &[Hotkey]) {
    let same = |new: &Hotkey, old: &Hotkey| !new.id.is_empty() && old.id == new.id;
    if sent.iter().all(|new| new.reading.is_empty()) {
        let renamed =
            |new: &Hotkey, old: &Hotkey| !old.actions.is_empty() && new.actions == old.actions;
        let found = recognise(sent, stored, same, |hotkey| &hotkey.name, renamed);
        for (new, old) in sent.iter_mut().zip(found) {
            if let Some(old) = old {
                new.reading.clone_from(&stored[old].reading);
            }
        }
    }
    let mut left: Vec<_> = stored.iter().collect();
    left.retain(|old| sent.iter().all(|new| new.reading != old.reading));
    for new in sent.iter_mut().filter(|new| new.reading.is_empty()) {
        if let Some(known) = left.iter().position(|old| same(new, old)) {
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
    use coldplate_ipc::Deed;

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
    fn a_list_changed_by_an_older_version_gives_no_id_of_before_to_another() {
        let mut before = vec![sound("", "A", "bell"), sound("", "A", "chime")];
        pin_all(&mut before, &mut []);
        let mut hotkeys = [doing("one", "A", "x"), doing("two", "B", "y")];
        pin_all(&mut [], &mut hotkeys);
        let changed = [
            vec![sound("", "A", "chime")],
            vec![sound("", "A", "gong"), sound("", "A", "chime")],
            vec![sound("", "A", "chime"), sound("", "A", "bell")],
        ];
        for mut now in changed {
            pin_all(&mut now, &mut []);
            assert!(ids(&now).iter().all(|id| !ids(&before).contains(id)));
        }
        let mut now = [doing("two", "A", "y")];
        pin_all(&mut [], &mut now);
        assert!(hotkeys.iter().all(|old| old.reading != now[0].reading));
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

    fn sound(id: &str, name: &str, sound: &str) -> OutputAction {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": name, "action": { "type": "sound", "sound": sound }
        }))
        .unwrap()
    }

    fn settled(sent: &[OutputAction], stored: &[OutputAction]) -> Vec<String> {
        let mut sent = sent.to_vec();
        settle_actions(&mut sent, stored, true);
        assert!(sent.iter().all(|action| is_id(&action.id)));
        ids(&sent)
    }

    #[test]
    fn a_list_from_an_older_window_gets_its_ids_back() {
        let stored = [action("a", "A"), sound("b", "B", "bell"), action("c", "C")];
        let mut sent = [action("", "A"), sound("", "B2", "bell"), action("", "C")];
        assert_eq!(settled(&sent, &stored), ["a", "b", "c"]);
        sent[2].delay = 5;
        assert_eq!(settled(&sent, &stored), ["a", "b", "c"]);
        sent.reverse();
        let turned = settled(&sent, &stored);
        assert_eq!([&turned[0], &turned[2]], ["c", "a"]);
        assert_ne!(turned[1], "a");
        assert_ne!(turned[1], "c");
        assert_eq!(settled(&[sent[2].clone()], &stored), ["a"]);
    }

    #[test]
    fn an_older_window_never_hands_the_reading_of_a_deleted_action_to_another() {
        let stored = [sound("a", "A", "bell"), sound("b", "B", "bell")];
        let swapped = [sound("", "A", "bell"), sound("", "New", "chime")];
        let ids = settled(&swapped, &stored);
        assert_eq!(ids[0], "a");
        assert_ne!(ids[1], "b");
        let moved = [sound("", "B", "bell"), sound("", "New", "bell")];
        let ids = settled(&moved, &stored);
        assert_eq!(ids[0], "b");
        assert_ne!(ids[1], "a");
        let empty = [action("a", "A"), action("b", "B")];
        let ids = settled(&[action("", "A"), action("", "New")], &empty);
        assert_ne!(ids[1], "b");
        let both = [sound("", "A2", "bell"), sound("", "B2", "bell")];
        let ids = settled(&both, &stored);
        assert!(ids.iter().all(|id| id != "a" && id != "b"));
    }

    #[test]
    fn two_actions_of_one_name_from_an_older_window_are_not_guessed() {
        let stored = [sound("a", "Same", "bell"), sound("b", "Same", "chime")];
        let turned = [sound("", "Same", "chime"), sound("", "Same", "bell")];
        assert_eq!(settled(&turned, &stored), ["b", "a"]);
        let alike = [sound("a", "Same", "bell"), sound("b", "Same", "bell")];
        let ids = settled(&[sound("", "Same", "bell")], &alike);
        assert!(ids[0] != "a" && ids[0] != "b");
        let changed = [sound("", "Same", "gong"), sound("", "Same", "chime")];
        let ids = settled(&changed, &stored);
        assert_ne!(ids[0], "a");
        assert_eq!(ids[1], "b");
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

    fn doing(id: &str, name: &str, page: &str) -> Hotkey {
        let page = page.into();
        Hotkey {
            actions: vec![Deed::ShowPage { page }],
            ..hotkey(id, "", name)
        }
    }

    fn readings(sent: &[Hotkey], stored: &[Hotkey]) -> Vec<String> {
        let mut sent = sent.to_vec();
        settle_hotkeys(&mut sent, stored);
        assert!(sent.iter().all(|hotkey| is_id(&hotkey.reading)));
        sent.into_iter().map(|hotkey| hotkey.reading).collect()
    }

    #[test]
    fn an_older_window_never_hands_the_reading_of_a_deleted_hotkey_to_another() {
        let mut stored = [doing("one", "A", "x"), doing("two", "B", "y")];
        stored[0].reading = "r1".into();
        stored[1].reading = "r2".into();
        let rekeyed = [doing("one", "A", "x"), doing("new", "B", "y")];
        assert_eq!(readings(&rekeyed, &stored), ["r1", "r2"]);
        let renamed_too = [doing("one", "A", "x"), doing("new", "C", "y")];
        assert_eq!(readings(&renamed_too, &stored), ["r1", "r2"]);
        let another = [doing("one", "A", "x"), doing("new", "C", "z")];
        let got = readings(&another, &stored);
        assert_eq!(got[0], "r1");
        assert_ne!(got[1], "r2");
        let turned = [doing("two", "B", "y"), doing("new", "A", "x")];
        assert_eq!(readings(&turned, &stored), ["r2", "r1"]);
        let turned_and_new = [doing("two", "B", "y"), doing("new", "C", "x")];
        let got = readings(&turned_and_new, &stored);
        assert_eq!(got[0], "r2");
        assert_ne!(got[1], "r1");
        stored[1].name = "A".into();
        let twins = [doing("n1", "A", "x"), doing("n2", "A", "y")];
        let got = readings(&twins, &stored);
        assert!(got.iter().all(|id| id != "r1" && id != "r2"));
    }

    #[test]
    fn a_window_that_knows_the_readings_gives_none_to_a_new_hotkey() {
        let stored = [hotkey("one", "r1", "Boost"), hotkey("two", "r2", "Boost")];
        let mut sent = [hotkey("two", "r2", "Boost"), hotkey("new", "", "Boost")];
        settle_hotkeys(&mut sent, &stored);
        assert_eq!(sent[0].reading, "r2");
        assert!(is_id(&sent[1].reading) && sent[1].reading != "r1");
    }
}
