use super::*;

fn parse(line: &str) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(std::iter::once("coldplatectl").chain(line.split(' ')))
}

#[test]
fn writes_check_firmware_only_on_the_device_the_command_targets() {
    for (line, target) in [
        ("set fan1.mode=pwm", None),
        ("alarm-recovery switch-on --confirm", None),
        ("alarm-recovery leave-off --confirm", None),
        ("settings-recovery keep --confirm", None),
        ("settings-recovery put-back --confirm", None),
        ("name fan1=Front", None),
        ("override --clear-all", None),
        ("restore settings.bin --apply", None),
        ("octo remember 12345-00042 --apply none", None),
        ("quadro set fan1.mode=pwm", Some("QUADRO")),
        ("quadro name fan1=Front", Some("QUADRO")),
        ("quadro restore settings.bin --apply", Some("QUADRO")),
        ("highflow set alarm.flow=50", Some("high flow NEXT")),
        ("highflow copy-effect 2 7 --apply", Some("high flow NEXT")),
        ("highflow name flow=Loop", Some("high flow NEXT")),
        ("highflow reset-volume --yes", Some("high flow NEXT")),
        (
            "highflow restore settings.bin --apply",
            Some("high flow NEXT"),
        ),
        ("farbwerk360 set led1=on", Some("farbwerk 360")),
        ("farbwerk360 copy-effect 1 2 --apply", Some("farbwerk 360")),
        (
            "farbwerk360 move-controller 2 --strip 2 --first-led 9 --apply",
            Some("farbwerk 360"),
        ),
        (
            "farbwerk360 duplicate-controller 2 --apply",
            Some("farbwerk 360"),
        ),
        (
            "farbwerk360 remove-controller 7 --apply",
            Some("farbwerk 360"),
        ),
        (
            "farbwerk360 restore settings.bin --apply",
            Some("farbwerk 360"),
        ),
        #[cfg(feature = "bench")]
        ("quadro feed soft1=off --apply", None),
        #[cfg(feature = "bench")]
        ("feed soft1=30", None),
        #[cfg(feature = "bench")]
        ("override fan1.output=50", None),
        #[cfg(feature = "bench")]
        ("leakshield feed --rpm 1000", Some("LEAKSHIELD")),
    ] {
        let command = parse(line).unwrap().command;
        assert!(writes(&command), "{line}");
        let heard = heard_for(&command).map(|(device, writing)| (device.name, writing));
        assert_eq!(heard, target.map(|device| (device, true)), "{line}");
    }
}

#[cfg(not(feature = "bench"))]
#[test]
fn a_shipped_build_sends_no_test_values() {
    for line in [
        "quadro feed",
        "quadro feed soft1=off --apply",
        "feed soft1=30",
        "override fan1.output=50",
        "override fan1.output=50 --clear-all",
        "override --clear-all --seconds 5",
        "override",
        "leakshield feed --rpm 1000",
        "homeassistant feed room 21",
    ] {
        assert!(parse(line).is_err(), "{line}");
    }
    assert!(writes(&parse("override --clear-all").unwrap().command));
}
