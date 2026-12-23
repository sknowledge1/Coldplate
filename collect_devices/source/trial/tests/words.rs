use super::super::plan::minutes;
use super::super::words::{changes, left_out};
use super::*;

#[test]
fn the_estimate_stays_near_the_plan() {
    for (product, planned) in [
        (OCTO, 41),
        (QUADRO, 38),
        (D5_NEXT, 30),
        (HIGH_FLOW, 9),
        (AQUAERO, 20),
        (LEAKSHIELD, 7),
        (AQUASTREAM_XT, 3),
        (FARBWERK_360, 5),
        (VISION, 1),
    ] {
        let mut f = facts_or_empty(product);
        f.truth = true;
        let minutes = minutes(&f);
        assert!((1..=planned).contains(&minutes), "{product:04x}: {minutes}");
    }
}

fn facts_or_empty(product: u16) -> Facts {
    if product == AQUASTREAM_XT {
        let device = Device::new(product, 1);
        let world = World::new(vec![device.clone()]);
        let status = world.link(0).feature(4, 66).unwrap();
        return Facts::new(product, &device.settings, &[], &status);
    }
    facts(&Device::new(product, 1020), called(product))
}

#[test]
fn a_person_reads_what_changes_and_what_is_left_out() {
    for product in [
        OCTO,
        QUADRO,
        D5_NEXT,
        HIGH_FLOW,
        AQUAERO,
        LEAKSHIELD,
        AQUASTREAM_XT,
        FARBWERK_360,
        VISION,
    ] {
        let mut f = facts_or_empty(product);
        f.truth = true;
        assert!(!changes(&f).is_empty(), "{product:04x}");
        assert_eq!(left_out(&f), Vec::<String>::new(), "{product:04x}");
    }
    let mut f = facts_or_empty(OCTO);
    assert!(
        changes(&f)
            .iter()
            .any(|t| t.contains("between 0 and 100 %"))
    );
    f.net = Some(false);
    assert!(
        changes(&f)
            .iter()
            .any(|t| t.contains("between 60 and 100 %"))
    );
    assert!(left_out(&f)[0].contains("nothing went below 60 %"));
    f.net = None;
    f.flow_alarm = true;
    put(&mut f.settings, 0x650, 1 << 2);
    super::super::seal(OCTO, &mut f.settings);
    let left = left_out(&f);
    assert!(left[0].starts_with("Output 3 "), "{left:?}");
    assert!(left[1].starts_with("Pumps "), "{left:?}");
    f.aquabus = true;
    assert!(left_out(&f)[0].contains("aquaero"));
    let unknown = Facts {
        product: 0xF0FF,
        ..Facts::default()
    };
    assert!(changes(&unknown).is_empty());
    assert_eq!(left_out(&unknown).len(), 1);
}
