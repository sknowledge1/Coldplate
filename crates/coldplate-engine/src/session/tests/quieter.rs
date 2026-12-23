#[expect(dead_code, reason = "the demo uses the rest of its model")]
#[path = "../../../../coldplate-ui/src/firmware.rs"]
mod firmware;

use coldplate_proto::octo::{CurvePoint, FanStatus, Temperature};
use firmware::{Drive, Firmware};

use super::asks::{ask, mark, set};
use super::*;

struct Demo {
    f: Fixture,
    firmware: Firmware,
    alone: Firmware,
    water: i16,
    time: u64,
    told: Vec<u8>,
}

impl Demo {
    fn new(water: i16, settings: &[(&str, i32)]) -> Self {
        let mut f = fixture();
        for fan in Fan::all() {
            for (setting, value) in [
                (Setting::MaximumPower(fan), 10_000),
                (Setting::StartupTemperature(fan), 2500),
                (Setting::TargetTemperature(fan), 3000),
                (Setting::FactorP(fan), 1000),
                (Setting::FactorI(fan), 200),
            ] {
                f.port.settings.set(setting, value).unwrap();
            }
            for point in CurvePoint::all() {
                let at = i32::try_from(point.index()).unwrap();
                for (setting, value) in [
                    (Setting::CurveTemperature(fan, point), 2500 + 100 * at),
                    (Setting::CurvePower(fan, point), 600 * at),
                ] {
                    f.port.settings.set(setting, value).unwrap();
                }
            }
        }
        for (name, value) in settings {
            f.port.settings.set(name.parse().unwrap(), *value).unwrap();
        }
        connect_again(&mut f);
        Self {
            f,
            firmware: Firmware::default(),
            alone: Firmware::default(),
            water,
            time: 0,
            told: Vec::new(),
        }
    }

    fn second(&mut self) -> [(Drive, Drive); Fan::COUNT] {
        let neutral = [Override::NONE; OVERRIDE_CHANNELS];
        let held = *self.f.port.overrides.last().unwrap_or(&neutral);
        let water = f32::from(self.water) / 100.0;
        let source = |raw: i32| (raw == 0).then_some(water);
        let settings = &self.f.port.settings;
        let fans = |held: &[Override]| std::array::from_fn(|fan| held[fan]);
        let turning = [true; Fan::COUNT];
        let drives = self.firmware.step(settings, &source, &fans(&held), turning);
        let alone = self.alone.step(settings, &source, &fans(&neutral), turning);
        let mut status = Status {
            firmware: 1021,
            ..Status::default()
        };
        status.temperatures[0] = Some(Temperature(self.water));
        for ((fan, drive), held) in status.fans.iter_mut().zip(&drives).zip(&held) {
            *fan = FanStatus {
                power_centipercent: (drive.output * 100.0).round() as u16,
                controller_centipercent: (drive.controller * 100.0).round() as u16,
                input_offset: held.input_offset,
                output_offset: held.output_offset,
                output_scale: held.output_scale as u16,
                ..FanStatus::default()
            };
        }
        self.told = status.to_report();
        self.sample_again();
        std::array::from_fn(|fan| (drives[fan], alone[fan]))
    }

    fn sample_again(&mut self) {
        self.time += 1;
        sample_report(&mut self.f, self.time, &self.told);
    }

    fn settled(&mut self) -> [f32; Fan::COUNT] {
        for _ in 0..4 {
            self.second();
        }
        self.second().map(|(now, _)| now.output)
    }
}

#[test]
fn quieter_slows_every_running_fan_but_stops_none() {
    let mut demo = Demo::new(
        3000,
        &[
            ("fan1.power", 6000),
            ("fan2.power", 2000),
            ("fan3.power", 800),
            ("fan4.power", 5000),
            ("fan4.minimum-power", 3000),
            ("fan5.mode", 2),
            ("fan6.mode", 2),
            ("fan6.minimum-power", 2000),
            ("fan7.mode", 1),
            ("fan7.target-temperature", 3100),
            ("fan8.mode", 5 + 2),
        ],
    );
    let before = demo.settled();
    assert_eq!(before, [60.0, 20.0, 8.0, 50.0, 30.0, 44.0, 0.0, 30.0]);
    ask(&mut demo.f, Ask::Trim { offset: -40.0 });
    let after = demo.settled();
    assert_eq!(after[..4], [20.0, 10.0, 8.0, 30.0]);
    for (output, lowest) in [(after[4], 10.0), (after[5], 20.0), (after[7], 10.0)] {
        assert!((lowest..=lowest + 3.0).contains(&output), "{after:?}");
    }
    assert_eq!(after[6], 0.0);
    ask(&mut demo.f, Ask::Trim { offset: 0.0 });
    assert_eq!(demo.settled(), before);
}

#[test]
fn quieter_follows_the_water_up_and_down_without_stopping_a_fan() {
    let mut demo = Demo::new(
        4000,
        &[
            ("fan1.mode", 2),
            ("fan2.mode", 2),
            ("fan2.minimum-power", 2000),
            ("fan3.mode", 1),
            ("fan4.mode", 2),
            ("fan4.hold-minimum-power", 1),
            ("fan4.minimum-power", 2500),
        ],
    );
    for number in 5..=8 {
        demo.f
            .port
            .settings
            .set(format!("fan{number}.power").parse().unwrap(), 4000)
            .unwrap();
    }
    connect_again(&mut demo.f);
    demo.settled();
    ask(&mut demo.f, Ask::Trim { offset: -30.0 });
    let falling = (2600..=4000).rev().step_by(5);
    let rising = (2600..=4000).step_by(5);
    for water in falling.chain(rising) {
        demo.water = water;
        for (fan, (now, alone)) in demo.second().into_iter().enumerate() {
            let floor = [10.0, 20.0, 10.0, 25.0, 10.0, 10.0, 10.0, 10.0][fan];
            let lowest = alone.output.min(floor) - 0.01;
            assert!(now.output >= lowest, "{fan} {water} {now:?} {alone:?}");
            if fan != 2 {
                assert!(now.output <= alone.output + 0.01, "{fan} {water}");
            }
        }
    }
    let warm = demo.settled();
    assert_eq!((warm[0], warm[4]), (60.0, 10.0));
}

#[test]
fn quieter_sends_nothing_while_a_curve_only_trembles() {
    let mut demo = Demo::new(2800, &[("fan1.mode", 2)]);
    demo.settled();
    ask(&mut demo.f, Ask::Trim { offset: -30.0 });
    let tremble = |demo: &mut Demo| {
        for step in 0..30 {
            demo.water = 2800 + [0, 7, -8, 3, -5, 8][step % 6];
            demo.second();
        }
        demo.f.port.overrides.len()
    };
    let settled = tremble(&mut demo);
    assert_eq!(tremble(&mut demo), settled);
}

#[test]
fn a_fan_held_in_the_demo_runs_at_that_power_through_quieter_and_cooler() {
    let mut demo = Demo::new(3000, &[("fan1.mode", 2)]);
    let own = Ask::Override {
        fan: 1,
        input_offset: 0.0,
        output_offset: 10.0,
        output_scale: 0.5,
    };
    ask(&mut demo.f, own);
    ask(&mut demo.f, Ask::Trim { offset: -20.0 });
    ask(
        &mut demo.f,
        Ask::Hold {
            fan: 1,
            power: 4000,
            stay: false,
        },
    );
    assert_eq!(demo.settled()[0], 40.0);
    ask(&mut demo.f, Ask::Trim { offset: 25.0 });
    assert_eq!(demo.settled()[0], 40.0);
    set(&mut demo.f, 1, "mode", 2);
    assert_eq!(demo.settled()[0], (30.0 + 10.0 + 25.0) * 0.5);
}

#[test]
fn quieter_restarts_a_fan_it_stopped_below_its_startup_temperature() {
    for (minimum, startup, warm, cold, gives) in
        [(2000, 3450, 3300, 3250, 20.0), (0, 3500, 3800, 3000, 10.0)]
    {
        for ends in [false, true] {
            let mut demo = Demo::new(
                warm,
                &[
                    ("fan1.mode", 2),
                    ("fan1.minimum-power", minimum),
                    ("fan1.startup-temperature", startup),
                ],
            );
            demo.settled();
            ask(&mut demo.f, Ask::Trim { offset: -50.0 });
            demo.settled();
            demo.water = cold;
            assert_eq!(demo.second()[0].0.output, 0.0);
            if ends {
                ask(&mut demo.f, Ask::Trim { offset: 0.0 });
                demo.sample_again();
            }
            demo.second();
            for _ in 0..6 {
                let (now, alone) = demo.second()[0];
                assert!((gives..=alone.output).contains(&now.output), "{now:?}");
            }
        }
    }
}

#[test]
fn quieter_does_not_start_a_fan_that_waits_for_its_startup_temperature() {
    let mut demo = Demo::new(
        2400,
        &[("fan1.mode", 2), ("fan1.startup-temperature", 3500)],
    );
    demo.settled();
    ask(&mut demo.f, Ask::Trim { offset: -50.0 });
    for water in (2400..3500).step_by(50) {
        demo.water = water;
        assert_eq!(demo.second()[0].0.output, 0.0, "{water}");
    }
}

#[test]
fn quieter_never_speeds_up_a_fan_whose_maximum_is_below_its_minimum() {
    let mut demo = Demo::new(
        3800,
        &[
            ("fan1.mode", 2),
            ("fan1.minimum-power", 5000),
            ("fan1.maximum-power", 2000),
        ],
    );
    let before = demo.settled()[0];
    ask(&mut demo.f, Ask::Trim { offset: -50.0 });
    assert_eq!(demo.settled()[0], before);
}

fn switched(demo: &mut Demo, globally: bool) {
    if globally {
        ask(&mut demo.f, Ask::SwitchGlobal { profile: 2 });
        demo.sample_again();
    } else {
        switch_to(&mut demo.f, 2);
    }
    let profile = demo.f.port.settings.get(Setting::ActiveProfile);
    assert_eq!(profile, 2);
}

#[test]
fn a_profile_switch_during_quieter_never_slows_the_pump_that_follows_a_fan() {
    for (mode, power) in [(2, 0), (0, 3000)] {
        for globally in [false, true] {
            let mut demo = Demo::new(
                3000,
                &[
                    ("fan1.power", 9000),
                    ("fan1.startup-temperature", 3500),
                    ("fan2.power", 6000),
                ],
            );
            ask(&mut demo.f, mark(2, true));
            handle(&mut demo.f, Request::SaveProfile { profile: 1 });
            let mut night = demo.f.port.settings.clone();
            for (name, value) in [("fan1.mode", mode), ("fan1.power", power), ("fan2.mode", 3)] {
                night.set(name.parse().unwrap(), value).unwrap();
            }
            let device = demo.f.session.device.as_ref().unwrap();
            device.profiles.save(2, night.as_report()).unwrap();
            demo.f.session.config.play.profiles.profiles[1].actions = vec![device_profile(2)];
            demo.settled();
            ask(&mut demo.f, Ask::Trim { offset: -40.0 });
            assert_eq!(demo.settled()[..2], [50.0, 60.0]);
            switched(&mut demo, globally);
            for _ in 0..6 {
                assert_eq!(demo.second()[1].0.output, 30.0, "{mode} {globally}");
            }
        }
    }
}

#[test]
fn a_fan_given_back_to_its_curve_during_quieter_keeps_running() {
    let mut demo = Demo::new(
        3000,
        &[("fan1.mode", 2), ("fan1.startup-temperature", 3500)],
    );
    demo.settled();
    ask(
        &mut demo.f,
        Ask::Hold {
            fan: 1,
            power: 10_000,
            stay: false,
        },
    );
    ask(&mut demo.f, Ask::Trim { offset: -50.0 });
    assert_eq!(demo.settled()[0], 50.0);
    set(&mut demo.f, 1, "mode", 2);
    demo.sample_again();
    for _ in 0..6 {
        let (now, alone) = demo.second()[0];
        assert!((10.0..=alone.output).contains(&now.output), "{now:?}");
    }
}

#[test]
fn a_fan_held_during_quieter_runs_at_that_power_from_the_first_second() {
    let mut demo = Demo::new(3500, &[("fan1.mode", 2)]);
    demo.settled();
    ask(&mut demo.f, Ask::Trim { offset: -40.0 });
    assert_eq!(demo.settled()[0], 20.0);
    let held = Ask::Hold {
        fan: 1,
        power: 3000,
        stay: false,
    };
    ask(&mut demo.f, held);
    for _ in 0..4 {
        assert_eq!(demo.second()[0].0.output, 30.0);
    }
}

#[test]
fn a_refused_hold_during_quieter_leaves_the_fan_in_quieter() {
    let mut demo = Demo::new(3500, &[("fan1.mode", 2)]);
    demo.settled();
    ask(&mut demo.f, Ask::Trim { offset: -40.0 });
    demo.f.port.refuse_write = true;
    let held = Ask::Hold {
        fan: 1,
        power: 3000,
        stay: false,
    };
    let refused = ask(&mut demo.f, held);
    assert!(matches!(refused.outcome.reply[..], [Event::Failed { .. }]));
    demo.f.port.refuse_write = false;
    assert_eq!(demo.settled()[0], 20.0);
}
