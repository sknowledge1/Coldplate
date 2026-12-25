use std::fs;
use std::thread;
use std::time::Duration;

use coldplate_engine::effects::{Doer as _, Failure, System};

fn told(system: &mut System, commands: &[&str]) -> Vec<Failure> {
    let mut failures = Vec::new();
    for command in commands {
        system.command(command, "Pump alarm");
        thread::sleep(Duration::from_millis(200));
        failures.extend(system.failures());
    }
    failures
}

fn failure(command: &str) -> Failure {
    Failure::Command {
        action: "Pump alarm".into(),
        command: command.into(),
    }
}

#[test]
fn a_command_that_fails_is_told_once_until_it_works_or_is_run_by_hand() {
    let mut system = System::default();
    let first = "coldplate-no-such-program 41.5";
    let warmer = "coldplate-no-such-program 41.6";
    assert_eq!(
        told(&mut system, &[first, warmer, warmer]),
        [failure(first)]
    );
    system.tell_failures_again();
    assert_eq!(told(&mut system, &[warmer]), [failure(warmer)]);
    assert_eq!(told(&mut system, &["true", first]), [failure(first)]);
}

#[test]
fn a_command_that_works_is_not_told() {
    let folder = tempfile::tempdir().unwrap();
    let mark = folder.path().join("ran");
    let command = format!("echo ran > '{}'", mark.display());
    assert_eq!(told(&mut System::default(), &[&command]), []);
    assert_eq!(fs::read_to_string(mark).unwrap(), "ran\n");
}
