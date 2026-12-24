use super::*;
use crate::octo::CurvePoint as Point;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lowest {
    Preset,
    Point(Point),
    Fallback,
    Minimum,
    Maximum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LowestOutput {
    pub centipercent: u16,
    pub cause: Lowest,
    pub can_stop: bool,
}

impl LowestOutput {
    pub fn lower_than(self, before: Self) -> bool {
        self.centipercent < before.centipercent || (self.can_stop && !before.can_stop)
    }
}

impl Settings {
    pub fn lowest_output(&self, channel: Channel) -> Option<LowestOutput> {
        let control = self.control(channel);
        let setup = self.setup(channel);
        let mut found = Vec::new();
        match control.mode {
            Mode::PowerPreset => found.push((control.power_centipercent, Lowest::Preset)),
            Mode::TargetTemperature | Mode::Flow => {}
            Mode::Curve => found.extend(
                Point::all().map(|p| (control.curve[p.index()].centipercent, Lowest::Point(p))),
            ),
            Mode::Other(_) => return None,
        }
        if control.mode != Mode::PowerPreset {
            found.push((setup.fallback_centipercent, Lowest::Fallback));
            found.push((setup.minimum_centipercent, Lowest::Minimum));
        }
        found.push((setup.maximum_centipercent, Lowest::Maximum));
        let (centipercent, cause) = found.into_iter().min_by_key(|(value, _)| *value)?;
        Some(LowestOutput {
            centipercent,
            cause,
            can_stop: control.mode != Mode::PowerPreset,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump_report() -> [u8; SETTINGS_REPORT_LEN] {
        let mut report = [0xa5; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x39..0x3f].fill(0);
        report[0x96..0x99].fill(0);
        report[0x9b..0xa7].fill(0);
        report[0xa9..0xed].fill(0);
        report[0xeb..0xed].copy_from_slice(&1000_u16.to_be_bytes());
        seal_report(&mut report);
        report
    }

    #[test]
    fn each_pump_edit_changes_only_its_own_bytes_and_the_checksum() {
        use FanField::*;
        let report = pump_report();
        let original = Settings::from_report(&report).unwrap();
        let mut cases = vec![
            (Mode, 0x96, 2),
            (Power, 0x97, 4321),
            (Minimum, 0x39, 2250),
            (Maximum, 0x3b, 10000),
            (Fallback, 0x3d, 8000),
            (Target, 0x9b, 3160),
            (FactorP, 0x9d, 30000),
            (FactorI, 0x9f, 800),
            (FactorD, 0xa1, 500),
            (ResetTime, 0xa3, 600),
            (Hysteresis, 0xa5, 65535),
            (Startup, 0xa9, -50),
            (Flow, 0xeb, 3000),
        ];
        for p in Point::all() {
            cases.push((Temperature(p), 0xab + 2 * p.index(), -250));
            cases.push((Output(p), 0xcb + 2 * p.index(), 9999));
        }
        for (field, at, value) in cases {
            let mut changed = original.clone();
            changed.set_control(Channel::Pump, field, value).unwrap();
            let mut expected = report;
            if field == Mode {
                expected[at] = 2;
            } else {
                expected[at..at + 2].copy_from_slice(&(value as i16).to_be_bytes());
            }
            seal_report(&mut expected);
            assert_eq!(changed.as_report(), expected, "{}", field.name());
            assert_eq!(field.get_on(Channel::Pump, &changed), value);
            let stored = field.get_on(Channel::Pump, &original);
            changed.set_control(Channel::Pump, field, stored).unwrap();
            assert_eq!(changed, original);
        }
    }

    #[test]
    fn pump_values_outside_the_known_range_are_refused() {
        use FanField::*;
        let original = Settings::from_report(&pump_report()).unwrap();
        for (field, value) in [
            (Mode, 4),
            (Mode, -1),
            (Flow, -1),
            (Flow, 65536),
            (Power, 10001),
            (Minimum, -1),
            (Fallback, 10001),
            (Target, 15001),
            (Startup, -5001),
            (FactorP, -1),
            (Hysteresis, 65536),
            (Output(Point::all().last().unwrap()), 10001),
        ] {
            let mut changed = original.clone();
            assert!(changed.set_control(Channel::Pump, field, value).is_err());
            assert_eq!(changed, original);
        }
        assert!(FanField::named_on(Channel::Pump, "source").is_err());
        assert!(FanField::named_on(Channel::Pump, "curve17.power").is_err());
        assert!(Power.parse_on(Channel::Pump, "100.01").is_err());
        assert_eq!(Power.parse_on(Channel::Pump, "0"), Ok(0));
        assert_eq!(Mode.parse_on(Channel::Pump, "flow"), Ok(3));
        assert!(Mode.parse_on(Channel::Fan, "flow").is_err());
        assert_eq!(Flow.parse_on(Channel::Pump, "120.5"), Ok(1205));
        assert!(FanField::named_on(Channel::Fan, "flow").is_err());
        assert!(Flow.parse_on(Channel::Pump, "49.9").is_err());
        assert!(Flow.parse_on(Channel::Pump, "300.1").is_err());
        for target in [0, 499, 3001, 65535] {
            let mut unset = original.clone();
            unset.set_control(Channel::Pump, Mode, 0).unwrap();
            unset.set_control(Channel::Pump, Flow, target).unwrap();
            unset.check_control(Channel::Pump).unwrap();
            let mut flowing = unset.clone();
            flowing.set_control(Channel::Pump, Mode, 3).unwrap();
            assert!(flowing.check_control(Channel::Pump).is_err());
            flowing.set_control(Channel::Pump, Flow, 1000).unwrap();
            flowing.check_control(Channel::Pump).unwrap();
            flowing.set_control(Channel::Pump, Mode, 0).unwrap();
            flowing.set_control(Channel::Pump, Flow, target).unwrap();
            assert_eq!(flowing, unset);
        }
        let mut broken = original;
        broken.report[0x39..0x3b].copy_from_slice(&10001_u16.to_be_bytes());
        seal_report(&mut broken.report);
        assert!(broken.set_control(Channel::Pump, Minimum, 2000).is_err());
        assert!(broken.check_control(Channel::Pump).is_err());
        assert!(broken.check_control(Channel::Fan).is_err());
    }

    #[test]
    fn the_lowest_pump_output_takes_presets_unraised_but_capped_and_every_curve_point() {
        use FanField::*;
        let mut settings = Settings::from_report(&pump_report()).unwrap();
        let mut set = |field, value| settings.set_control(Channel::Pump, field, value).unwrap();
        set(Minimum, 3000);
        set(Maximum, 10000);
        set(Fallback, 8000);
        set(Power, 1500);
        let pump = |settings: &Settings| settings.lowest_output(Channel::Pump).unwrap();
        let preset = pump(&settings);
        assert_eq!(
            preset,
            LowestOutput {
                centipercent: 1500,
                cause: Lowest::Preset,
                can_stop: false
            }
        );
        let mut set = |field, value| settings.set_control(Channel::Pump, field, value).unwrap();
        set(Minimum, 0);
        set(Maximum, 1000);
        let capped = pump(&settings);
        assert_eq!(
            capped,
            LowestOutput {
                centipercent: 1000,
                cause: Lowest::Maximum,
                can_stop: false
            }
        );
        assert!(capped.lower_than(preset) && !preset.lower_than(capped));
        let mut set = |field, value| settings.set_control(Channel::Pump, field, value).unwrap();
        set(Maximum, 1500);
        assert_eq!(pump(&settings), preset);
        let mut set = |field, value| settings.set_control(Channel::Pump, field, value).unwrap();
        set(Maximum, 10000);
        set(Minimum, 3000);
        set(Mode, 2);
        for (i, p) in Point::all().enumerate() {
            set(Temperature(p), 2000 + 100 * i as i32);
            set(Output(p), 4000 + 100 * i as i32);
        }
        let curve = pump(&settings);
        assert_eq!((curve.centipercent, curve.cause), (3000, Lowest::Minimum));
        assert!(curve.can_stop && curve.lower_than(preset) && preset.lower_than(curve));
        let fifth = Point::all().nth(4).unwrap();
        let mut set = |field, value| settings.set_control(Channel::Pump, field, value).unwrap();
        set(Output(fifth), 0);
        let zero = pump(&settings);
        assert_eq!((zero.centipercent, zero.cause), (0, Lowest::Point(fifth)));
        let mut set = |field, value| settings.set_control(Channel::Pump, field, value).unwrap();
        set(Output(fifth), 4400);
        set(Fallback, 1200);
        let fallback = pump(&settings);
        assert_eq!(
            (fallback.centipercent, fallback.cause),
            (1200, Lowest::Fallback)
        );
        assert!(fallback.lower_than(curve) && !curve.lower_than(fallback));
        let mut set = |field, value| settings.set_control(Channel::Pump, field, value).unwrap();
        set(Mode, 1);
        let target = pump(&settings);
        assert_eq!(
            (target.centipercent, target.cause),
            (1200, Lowest::Fallback)
        );
        assert!(target.can_stop);
        settings.report[0x99..0x9b].fill(0xff);
        settings.set_control(Channel::Pump, Mode, 3).unwrap();
        assert_eq!(settings.check_control(Channel::Pump), Ok(()));
        assert_eq!(pump(&settings), target);
        settings.report[0x96] = 7;
        assert_eq!(settings.lowest_output(Channel::Pump), None);
    }
}
