use std::env;
use std::io::Write as _;
use std::sync::atomic::Ordering;
use std::time::Duration;

use super::exec::{Desk, Progress, PumpTest, Report, Task, Unit, run};
use super::keep::Keep;
use super::safety::Heat;
use super::{AQUAERO, AQUASTREAM_XT, Called, D5_NEXT, OCTO, QUADRO, save_by_feature};
use crate::claim::{Claim, Clock, Spot, login_start, signals, started_for_restore};
use crate::comfort::{Awake, Thermometer};

const ARGUMENTS: [&str; 4] = [
    "trial::guest::program",
    "--exact",
    "--ignored",
    "--nocapture",
];

struct Screen(Thermometer);

impl Desk for Screen {
    fn show(&self, progress: &Progress) {
        println!("test {} left {}", progress.test, progress.left);
        if let Some(warning) = &progress.warning {
            println!("warning {warning}");
        }
        _ = std::io::stdout().flush();
    }
    fn stopped(&self) -> bool {
        signals().load(Ordering::Relaxed)
    }
    fn heat(&self) -> Heat {
        self.0.read()
    }
}

fn units(products: &[u16], keep: &Keep) -> Vec<Unit> {
    Spot::all()
        .into_iter()
        .filter(|spot| products.contains(&spot.product))
        .map(|spot| Unit {
            key: spot.port.clone(),
            serial: spot.serial.clone(),
            product: spot.product,
            name: spot.port.clone(),
            link: Box::new(Claim::take(&spot, keep, true).unwrap()),
            claimed: true,
            agreed: true,
            called: match spot.product {
                OCTO => [vec![Called::Fan; 6], vec![Called::Pump, Called::Empty]].concat(),
                QUADRO => vec![Called::Fan, Called::Fan, Called::Pump, Called::Empty],
                AQUAERO => vec![Called::Fan; 4],
                D5_NEXT | AQUASTREAM_XT => vec![Called::Fan],
                _ => Vec::new(),
            },
            aquabus: false,
            save_by_feature: save_by_feature(spot.product, &[]),
        })
        .collect()
}

fn tell(report: &Report) {
    for unit in &report.units {
        println!(
            "end {} steps {} restored {:?} ended {:?} net {:?}",
            unit.key,
            unit.steps.len(),
            unit.restored,
            unit.ended,
            unit.facts.net
        );
        for (n, turn) in unit.facts.found.iter().enumerate() {
            println!("output {} {turn:?}", n + 1);
        }
        let mut last = "";
        for step in &unit.steps {
            if step.test != last {
                println!("at {} {}", step.at, step.test);
                last = step.test;
            }
        }
        let slow = unit.steps.iter().map(|s| s.took).max();
        println!("slowest answer {slow:?} ms");
    }
    println!("stopped {:?} danger {:?}", report.stopped, report.danger);
}

#[test]
#[ignore = "writes to a virtual device inside the virtual computer"]
fn program() {
    if let Some(done) = started_for_restore() {
        std::process::exit(i32::from(!done));
    }
    let machine = std::fs::read_to_string("/sys/class/dmi/id/sys_vendor").unwrap_or_default();
    assert_eq!(
        machine.trim(),
        "QEMU",
        "run this only in the virtual computer"
    );
    let place = env::var("COLDPLATE_GUEST").expect("the products to test");
    let products: Vec<u16> = place
        .split(',')
        .map(|p| u16::from_str_radix(p, 16).unwrap())
        .collect();
    let keep = Keep::open().unwrap();
    let login = login_start(&ARGUMENTS).unwrap();
    let awake = Awake::keep(keep.folder());
    println!("sleep blocked {}", awake.is_ok());
    let quick = env::var("COLDPLATE_GUEST_QUICK").ok();
    let mut task = Task {
        quick: quick.map(|ms| Duration::from_millis(ms.parse().unwrap())),
        ..Task::default()
    };
    let screen = Screen(Thermometer::new());
    signals();
    let first = units(&products, &keep);
    assert!(!first.is_empty(), "no device");
    println!("start");
    let report = run(
        first,
        &task,
        &keep,
        Some(&login),
        &screen,
        &Clock::default(),
    );
    tell(&report);
    println!("pending {} login {}", keep.pending().len(), login.present());
    if let Ok(n) = env::var("COLDPLATE_GUEST_ZERO") {
        let output: usize = n.parse().unwrap();
        let found = report.units[0].facts.found[output].unwrap();
        task.zero = vec![PumpTest {
            unit: 0,
            output,
            found,
        }];
        let again = units(&products, &keep);
        let report = run(
            again,
            &task,
            &keep,
            Some(&login),
            &screen,
            &Clock::default(),
        );
        tell(&report);
        println!("pending {} login {}", keep.pending().len(), login.present());
    }
}
