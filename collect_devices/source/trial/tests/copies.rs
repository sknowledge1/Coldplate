use super::super::MISSING;
use super::*;

#[test]
fn a_sensor_that_is_no_longer_fed_shows_how_long_the_device_keeps_it() {
    for (product, expires) in [(OCTO, 15_000), (QUADRO, 7_000)] {
        let (_, report) = moments(&Device::new(product, 1020));
        let sensors = board(product).unwrap().sensors.unwrap();
        let fed = |status: &[u8]| sensors.read(status).unwrap().iter().any(|s| s.0 != MISSING);
        let mut seen = 0;
        for step in &report.units[0].steps {
            let gone = step.status.iter().position(|(_, report)| !fed(report));
            if let (Write::Bulk(packet), Some(gone @ 1..)) = (&step.write, gone) {
                assert_eq!(packet[0], 4);
                let after = step.status[gone].0;
                assert!((expires..expires + 1_100).contains(&after), "{after}");
                seen += 1;
            }
        }
        assert!(seen > 0);
    }
}
