use std::fs;
use std::thread;
use std::time::Duration;

use coldplate_engine::effects::{Doer as _, Failure, System};
use coldplate_ipc::Action;

const TYPO: &str = "coldplate-no-such-program {value}";
const OTHER: &str = "false";

fn told(system: &mut System, commands: &[(&str, &str)]) -> Vec<Failure> {
    let mut failures = Vec::new();
    for (written, value) in commands {
        let command = written.replace("{value}", value);
        system.command_of(&command, written, "Pump alarm");
        thread::sleep(Duration::from_millis(200));
        failures.extend(system.failures());
    }
    failures
}

fn failure(written: &str) -> Failure {
    Failure::Command {
        action: "Pump alarm".into(),
        command: written.into(),
    }
}

fn by_hand(system: &mut System, written: &str) {
    let action = Action::RunCommand {
        command: written.into(),
    };
    system.tell_failures_again(&action, "Pump alarm");
}

#[test]
fn a_command_that_fails_is_told_once_until_it_works_or_is_run_by_hand() {
    let mut system = System::default();
    let runs = [(TYPO, "41.5"), (OTHER, ""), (TYPO, "41.6"), (OTHER, "")];
    assert_eq!(told(&mut system, &runs), [failure(TYPO), failure(OTHER)]);
    by_hand(&mut system, OTHER);
    assert_eq!(told(&mut system, &runs), [failure(OTHER)]);
}

#[test]
fn a_command_that_works_is_not_told() {
    let folder = tempfile::tempdir().unwrap();
    let mark = folder.path().join("ran").display().to_string();
    let command = "test ! -e '{value}' && echo ran > '{value}'";
    let mut system = System::default();
    assert_eq!(told(&mut system, &[(command, &mark)]), []);
    assert_eq!(told(&mut system, &[(command, &mark)]), [failure(command)]);
    assert_eq!(fs::read_to_string(&mark).unwrap(), "ran\n");
    fs::remove_file(&mark).unwrap();
    let again = [(command, mark.as_str()); 2];
    assert_eq!(told(&mut system, &again), [failure(command)]);
}
