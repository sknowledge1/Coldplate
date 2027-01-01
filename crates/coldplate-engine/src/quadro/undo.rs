use std::fs;
use std::io;
use std::path::Path;

use coldplate_ipc::quadro::{Part, Target};

use crate::profiles;

pub(super) fn recall(folder: &Path, target: &Target, part: Part, live: &[u8]) -> Option<Vec<u8>> {
    // A load may change the profile, so any copy whose result is on the device counts.
    target
        .undo_files(folder, part)
        .iter()
        .find_map(|file| target.undone(&fs::read(file).ok()?, live))
}

/// Keeps the copy that fits the report on the device, until the new one does.
pub(super) fn stage(
    folder: &Path,
    target: &Target,
    part: Part,
    [before, after]: [&[u8]; 2],
    live: &[u8],
) -> io::Result<()> {
    let path = target.undo_file(folder, part);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let pair = target.undo_pair(before, after).map_err(io::Error::other)?;
    profiles::stage(&path, &pair, |pair| target.undone(pair, live))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_staged_change_the_device_still_shows_is_offered_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let target = Target {
            serial: "00000-00004".into(),
            firmware: 1034,
            profile: Some(1),
            demo: false,
        };
        let (a, b, c) = (vec![3, 1, 1], vec![3, 2, 2], vec![3, 3, 3]);
        let recall = |part, live: &[u8]| recall(folder, &target, part, live);
        assert_eq!(recall(Part::Settings, &a), None);

        stage(folder, &target, Part::Settings, [&a, &b], &a).unwrap();
        assert_eq!(recall(Part::Settings, &a), None);
        assert_eq!(recall(Part::Settings, &b), Some(a.clone()));
        assert_eq!(recall(Part::Names, &b), None);

        stage(folder, &target, Part::Settings, [&b, &a], &b).unwrap();
        assert_eq!(recall(Part::Settings, &a), Some(b.clone()));
        assert_eq!(recall(Part::Settings, &b), Some(a.clone()));

        stage(folder, &target, Part::Settings, [&a, &c], &a).unwrap();
        assert_eq!(recall(Part::Settings, &a), Some(b.clone()));
        assert_eq!(recall(Part::Settings, &c), Some(a.clone()));

        let d = vec![3, 4, 4];
        stage(folder, &target, Part::Settings, [&a, &d], &c).unwrap();
        assert_eq!(recall(Part::Settings, &d), Some(a.clone()));
        assert_eq!(recall(Part::Settings, &c), Some(a.clone()), "not written");
        stage(folder, &target, Part::Settings, [&a, &b], &c).unwrap();
        assert_eq!(recall(Part::Settings, &c), Some(a.clone()));
        stage(folder, &target, Part::Settings, [&b, &a], &b).unwrap();
        stage(folder, &target, Part::Settings, [&a, &c], &a).unwrap();
        assert_eq!(recall(Part::Settings, &a), Some(b.clone()));

        let path = target.undo_file(folder, Part::Settings);
        fs::write(path.with_extension("pending"), b"incomplete").unwrap();
        assert_eq!(recall(Part::Settings, &a), Some(b.clone()));
        assert_eq!(recall(Part::Settings, &c), None);
        assert_eq!(recall(Part::Settings, &[3, 9, 9]), None);

        let other = Target {
            firmware: 1033,
            ..target.clone()
        };
        fs::copy(&path, other.undo_file(folder, Part::Settings)).unwrap();
        assert_eq!(super::recall(folder, &other, Part::Settings, &a), None);
        let loaded = Target {
            profile: Some(2),
            ..target.clone()
        };
        let found = |live: &[u8]| super::recall(folder, &loaded, Part::Settings, live);
        assert_eq!(
            found(&a),
            Some(b.clone()),
            "after a load of another profile"
        );
        stage(folder, &loaded, Part::Settings, [&a, &c], &a).unwrap();
        assert_eq!(recall(Part::Settings, &c), Some(a.clone()));
        let demo = Target {
            demo: true,
            ..target.clone()
        };
        assert_eq!(super::recall(folder, &demo, Part::Settings, &a), None);

        stage(folder, &target, Part::Names, [&[8, 1], &[8, 2]], &[8, 1]).unwrap();
        assert_eq!(recall(Part::Names, &[8, 2]), Some(vec![8, 1]));
        assert_eq!(recall(Part::Settings, &a), Some(b));
    }
}
