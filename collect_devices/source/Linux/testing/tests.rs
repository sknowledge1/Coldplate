use super::*;
use crate::ask::{Reply, Topic, questions};
use crate::demo;
use crate::trial::LEAKSHIELD;
use crate::trial::readings::Turn;

fn answered(copies: &[Recording], choice: impl Fn(u8, Topic) -> usize) -> Answers {
    let asked = questions(copies);
    let mut answers = Answers::default();
    answers.expect(&asked);
    for question in &asked {
        let choice = choice(question.place, question.topic);
        answers.give(question, &Reply::Choice(choice));
    }
    answers
}

pub(crate) fn started(copies: &[Recording]) -> (Tests, Running) {
    let answers = answered(copies, |_, _| 1);
    let mut tests = Tests::offer(copies, &answers, true).unwrap();
    tests.offers[1].agreed = true;
    let running = tests.start(false);
    tests.demo = false;
    (tests, running)
}

fn end(running: &Running) -> Ended {
    loop {
        match running.news() {
            Some(News::Ended(ended)) => return ended,
            Some(News::Sleeps(why) | News::Failed(why)) => panic!("{why}"),
            _ => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

fn finish(tests: &mut Tests, copies: &mut [Recording], running: &Running) {
    tests.ended(copies, end(running)).unwrap();
}

#[test]
fn a_doubt_counts_as_pump_aquabus_and_alarm() {
    let copies = demo::recordings();
    let unsure = answered(&copies, |_, _| 0);
    let quadro = facts(&copies[0], &unsure);
    assert!(!quadro.alarms_off);
    assert_eq!(quadro.called, [Called::Unsure; 4]);
    assert!((0..4).all(|n| quadro.pump(n)));
    let sure = answered(&copies, |_, topic| match topic {
        Topic::Output(3) => 2,
        Topic::Output(_) => 1,
        Topic::Alarms => 2,
        _ => 0,
    });
    let quadro = facts(&copies[0], &sure);
    assert!(quadro.alarms_off);
    assert_eq!(quadro.called[2..], [Called::Fan, Called::Pump]);
    let mut wired = Answers::default();
    for (said, counts) in [(Said::Unsure, true), (Said::Yes, true), (Said::No, false)] {
        wired.aquabus.insert((1, 2), said);
        assert_eq!(facts(&copies[0], &wired).aquabus, counts);
        assert!(!facts(&copies[1], &wired).aquabus);
    }
}

#[test]
fn nothing_is_agreed_until_the_person_says_so() {
    let copies = demo::recordings();
    let answers = answered(&copies, |_, topic| match topic {
        Topic::Output(7) => 2,
        Topic::Alarms => 2,
        _ => 1,
    });
    let tests = Tests::offer(&copies, &answers, true).unwrap();
    assert!(tests.offers.iter().all(|offer| !offer.agreed));
    assert!(tests.offers.iter().all(|offer| !offer.changes.is_empty()));
    assert_eq!(tests.offers[1].pumps.len(), 1);
    assert!(!tests.offers[1].pumps[0].agreed);
    assert_eq!(tests.time(), None);
}

#[test]
fn an_output_with_a_pump_and_fans_gets_no_pump_test() {
    let copies = demo::recordings();
    let offered = |choice| {
        let answers = answered(&copies, |_, topic| match topic {
            Topic::Output(7) => choice,
            Topic::Alarms => 2,
            _ => 1,
        });
        let mut tests = Tests::offer(&copies, &answers, true).unwrap();
        tests.offers.remove(1)
    };
    let (pump, shared) = (offered(2), offered(3));
    assert_eq!((pump.pumps.len(), shared.pumps.len()), (1, 0));
    assert_eq!(shared.changes, pump.changes);
    assert_eq!(pump.left_out, [""; 0]);
    let why = "Output 8: the pump test is left out, because the speed shown may be that of a fan.";
    assert_eq!(shared.left_out, [why]);
}

#[test]
fn the_steps_land_in_the_recording_of_the_tested_device() {
    let mut copies = demo::recordings();
    let answers = answered(&copies, |_, topic| match topic {
        Topic::Output(7) => 2,
        Topic::Alarms => 2,
        _ => 1,
    });
    let mut tests = Tests::offer(&copies, &answers, true).unwrap();
    tests.offers[1].agreed = true;
    tests.offers[1].pumps[0].agreed = true;
    let running = tests.start(false);
    finish(&mut tests, &mut copies, &running);
    assert!(copies[0].reactions.is_empty());
    let first = copies[1].reactions.len();
    assert!(first > 0);
    assert_eq!(tests.pump_tests().len(), 1);
    let running = tests.start_pumps();
    finish(&mut tests, &mut copies, &running);
    let steps = &copies[1].reactions;
    assert!(steps[first..].iter().any(|step| step.test == "pump-stop"));
    assert!(steps.is_sorted_by_key(|step| step.at));
    assert!(tests.pump_tests().is_empty());
    assert!(tests.back());
}

#[test]
fn a_missing_device_without_a_yes_does_not_hold_up_the_others() {
    let copies = demo::recordings();
    let answers = answered(&copies, |_, _| 1);
    let mut tests = Tests::offer(&copies, &answers, true).unwrap();
    let names: Vec<_> = tests.offers.iter().map(|o| o.name.clone()).collect();
    let without = |gone: &str| {
        let gone = gone.to_owned();
        move |offer: &Offer, _: bool| {
            let there = (offer.name != gone).then(|| offer.name.clone());
            there.ok_or_else(|| "gone".to_owned())
        }
    };
    tests.offers[1].agreed = true;
    let chosen = tests.chosen(|offer| offer.agreed);
    let mut zero = [PumpTest {
        unit: 1,
        output: 7,
        found: Turn::default(),
    }];
    assert_eq!(
        open(&chosen, &mut zero, without(&names[0])),
        Ok(vec![names[1].clone()])
    );
    assert_eq!(zero[0].unit, 0);
    let why = Err(format!("{}: gone", names[1]));
    assert_eq!(open(&chosen, &mut zero, without(&names[1])), why);
}

#[test]
fn a_run_that_could_test_nothing_says_why() {
    let mut copies = demo::recordings();
    let answers = answered(&copies, |_, _| 1);
    let mut tests = Tests::offer(&copies, &answers, true).unwrap();
    tests.offers[1].agreed = true;
    let outcome = Outcome {
        key: tests.offers[1].key.clone(),
        steps: Vec::new(),
        whole: true,
        ended: None,
        restored: Ok(()),
        facts: Facts {
            product: LEAKSHIELD,
            ..Facts::default()
        },
    };
    let report = Report {
        units: vec![outcome],
        stopped: None,
        danger: None,
    };
    let pumps = false;
    let why = tests.ended(&mut copies, Ended { pumps, report });
    assert!(
        why.unwrap_err()
            .starts_with("The connected devices do not show")
    );
}

#[test]
fn a_run_that_ends_early_never_replaces_a_complete_one() {
    let mut copies = demo::recordings();
    let answers = answered(&copies, |_, _| 1);
    let mut tests = Tests::offer(&copies, &answers, true).unwrap();
    tests.offers[1].agreed = true;
    let running = tests.start(false);
    std::thread::sleep(DEMO * 2);
    running.stop();
    let short = end(&running).report;
    let whole = end(&tests.start(false)).report;
    let mut again = |report: &Report| {
        let mut tests = Tests::offer(&copies, &answers, true).unwrap();
        tests.offers[1].agreed = true;
        let (pumps, report) = (false, report.clone());
        tests.ended(&mut copies, Ended { pumps, report }).unwrap();
        (copies[1].reactions.len(), tests.told())
    };
    let (early, all) = (again(&short).0, again(&whole).0);
    assert!(0 < early && early < all);
    let (mut hot, mut gone, mut changed) = (short.clone(), short.clone(), whole.clone());
    hot.stopped = Some(Stop::WaterHot);
    gone.stopped = None;
    gone.units[1].ended = Some("gone".into());
    changed.units[1].restored = Err("gone".into());
    for report in [&short, &hot, &gone, &changed] {
        let (steps, told) = again(report);
        assert_eq!(steps, all);
        assert_eq!(told[1].1[0], "The results of the earlier run are kept.");
    }
    let mut other = whole.clone();
    other.stopped = Some(Stop::Person);
    other.units[1].steps.truncate(early);
    assert_eq!(again(&other).0, early);
}

#[test]
fn stopping_keeps_the_steps_and_drops_the_pump_test() {
    let mut copies = demo::recordings();
    let answers = answered(&copies, |_, topic| match topic {
        Topic::Output(7) => 2,
        _ => 1,
    });
    let mut tests = Tests::offer(&copies, &answers, true).unwrap();
    tests.offers[1].agreed = true;
    tests.offers[1].pumps[0].agreed = true;
    let running = tests.start(false);
    std::thread::sleep(DEMO * 2);
    running.stop();
    finish(&mut tests, &mut copies, &running);
    assert!(!copies[1].reactions.is_empty());
    assert!(tests.pump_tests().is_empty());
    let told = tests.told();
    assert_eq!(told[0].0, Stop::Person.text());
    assert_eq!(told[0].1, ["Every setting is back as it was before."]);
}
