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
        ("quadro restore settings.bin --apply", Some("QUADRO")),
        (
            "highflow restore settings.bin --apply",
            Some("high flow NEXT"),
        ),
        (
            "farbwerk360 restore settings.bin --apply",
            Some("farbwerk 360"),
        ),
    ] {
        let command = parse(line).unwrap().command;
        assert!(writes(&command), "{line}");
        let heard = heard_for(&command).map(|(device, writing)| (device.name, writing));
        assert_eq!(heard, target.map(|device| (device, true)), "{line}");
    }
}
