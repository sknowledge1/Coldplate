use std::collections::HashMap;

use zbus::zvariant::OwnedValue;

use super::Report;

// UDisks Drive.Ata.SmartGetAttributes, including libblockdev's pretty units.
pub(super) type Attribute = (
    u8,
    String,
    u16,
    i32,
    i32,
    i32,
    i64,
    i32,
    HashMap<String, OwnedValue>,
);
const COUNT: i32 = 1;
const PERCENT: i32 = 6;
const MEGABYTES: i32 = 7;

fn count(attribute: &Attribute) -> Option<u64> {
    u64::try_from(attribute.6).ok()
}

fn bytes(attribute: &Attribute) -> Option<u64> {
    count(attribute)?.checked_mul(1_000_000)
}

pub(super) fn apply(report: &mut Report, attributes: Vec<Attribute>) {
    let find = |id, name: &str, unit| {
        attributes
            .iter()
            .find(|a| a.0 == id && a.1 == name && a.7 == unit)
    };
    report.cycles = find(12, "power-cycle-count", COUNT).and_then(count);

    // libatasmart assumes 32 MiB per unit even on drives counting single
    // sectors. Only its Intel 320 mapping identifies both E1 and E9 this way.
    let (Some(writes), Some(wear)) = (
        find(225, "total-lbas-written", MEGABYTES),
        find(233, "media-wearout-indicator", PERCENT),
    ) else {
        return;
    };
    report.writes = bytes(writes);
    report.reads = find(242, "total-lbas-read", MEGABYTES).and_then(bytes);
    report.unsafe_shutdowns = find(192, "power-off-retract-count", COUNT).and_then(count);
    // The normalized indicator goes from 100 to 1. The raw count
    // and the spare capacity at ID 232 do not measure life left.
    report.remaining = u8::try_from(wear.3).ok().filter(|v| (1..=100).contains(v));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attr(id: u8, name: &str, unit: i32, pretty: i64) -> Attribute {
        (id, name.into(), 0, 84, -1, -1, pretty, unit, HashMap::new())
    }

    #[test]
    fn generic_ata_disk_does_not_inherit_ssd_units_or_wear() {
        let mut report = Report::default();
        apply(
            &mut report,
            vec![
                attr(12, "power-cycle-count", COUNT, 13),
                attr(192, "power-off-retract-count", COUNT, 4),
                attr(232, "endurance-remaining", PERCENT, 100),
                attr(241, "total-lbas-written", MEGABYTES, 500),
                attr(242, "total-lbas-read", MEGABYTES, 700),
            ],
        );
        assert_eq!(report.cycles, Some(13));
        assert_eq!(report.remaining, None);
        assert_eq!(report.unsafe_shutdowns, None);
        assert_eq!(report.writes, None);
        assert_eq!(report.reads, None);
    }

    #[test]
    fn intel_320_uses_normalized_wear_and_already_converted_totals() {
        let mut report = Report::default();
        apply(
            &mut report,
            vec![
                attr(192, "power-off-retract-count", COUNT, 7),
                attr(225, "total-lbas-written", MEGABYTES, 3355),
                attr(233, "media-wearout-indicator", PERCENT, 0),
                attr(242, "total-lbas-read", MEGABYTES, 6710),
            ],
        );
        assert_eq!(report.remaining, Some(84));
        assert_eq!(report.unsafe_shutdowns, Some(7));
        assert_eq!(report.writes, Some(3_355_000_000));
        assert_eq!(report.reads, Some(6_710_000_000));
    }
}
