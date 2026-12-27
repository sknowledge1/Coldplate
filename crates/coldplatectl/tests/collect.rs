use std::process::Command;

#[test]
fn collect_passes_terminal_options_to_the_collector() {
    let collector = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/collector.sh");
    for options in [
        &[][..],
        &["--demo", "--seconds", "17"],
        &["--backup", "Device backups/OCTO"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_coldplatectl"))
            .env_clear()
            .env("COLDPLATE_COLLECTOR", collector)
            .arg("collect")
            .args(options)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let received = String::from_utf8(output.stdout).unwrap();
        let mut arguments = received.lines();
        assert_eq!(arguments.next(), Some("--cli"));
        assert_eq!(arguments.collect::<Vec<_>>(), options);
    }
}
