use std::collections::HashSet;

use coldplate_proto::quadro::{CurvePoint, Fan, Setting, Settings, pump_risk};

use crate::SettingChange;
use crate::i18n::{tr, trf};

pub struct Preview {
    pub settings: Settings,
    pub low: bool,
    pub outputs: Vec<Fan>,
}

pub fn changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    before
        .differences(after)
        .into_iter()
        .map(|d| SettingChange {
            name: d.setting.to_string(),
            value: d.to,
        })
        .collect()
}

fn output(setting: Setting) -> Option<Fan> {
    match setting {
        Setting::Mode(fan)
        | Setting::Source(fan)
        | Setting::PowerPreset(fan)
        | Setting::StartBoost(fan)
        | Setting::HoldMinimumPower(fan)
        | Setting::MinimumPower(fan)
        | Setting::MaximumPower(fan)
        | Setting::FallbackPower(fan)
        | Setting::ChartMaximumSpeed(fan)
        | Setting::TargetTemperature(fan)
        | Setting::FactorP(fan)
        | Setting::FactorI(fan)
        | Setting::FactorD(fan)
        | Setting::ResetTime(fan)
        | Setting::Hysteresis(fan)
        | Setting::StartupTemperature(fan)
        | Setting::CurveTemperature(fan, _)
        | Setting::CurvePower(fan, _) => Some(fan),
        _ => None,
    }
}

pub fn preview(before: &Settings, changes: &[SettingChange]) -> Result<Preview, String> {
    let mut settings = before.clone();
    let mut seen = HashSet::new();
    let mut touched = [false; Fan::COUNT];
    let mut low = false;
    for change in changes {
        let key = change.name.parse::<Setting>().map_err(|e| e.to_string())?;
        if !seen.insert(key) {
            return Err(tr("The same QUADRO setting was given twice."));
        }
        settings.set(key, change.value).map_err(|e| e.to_string())?;
        if change.value != before.get(key) {
            if let Some(fan) = output(key) {
                touched[fan.index()] = true;
            }
            low |= pump_risk(key, change.value).is_some();
        }
    }
    let mut outputs = Vec::new();
    for fan in Fan::all() {
        let mut controller = fan;
        let mut visited = [false; Fan::COUNT];
        let mut affected = false;
        let mut switched = false;
        loop {
            affected |= touched[controller.index()];
            if std::mem::replace(&mut visited[controller.index()], true) {
                if affected {
                    return Err(tr("Fans cannot follow each other in a loop."));
                }
                break;
            }
            let mode = Setting::Mode(controller);
            switched |= before.get(mode) != settings.get(mode);
            let Some(next) = Fan::new((settings.get(mode) - 3) as usize) else {
                break;
            };
            controller = next;
        }
        if !affected {
            continue;
        }
        outputs.push(fan);
        if settings.get(Setting::MinimumPower(fan)) > settings.get(Setting::MaximumPower(fan)) {
            return Err(trf(
                "Fan {0} has a minimum power above its maximum.",
                &[&fan.number()],
            ));
        }
        let mode = settings.get(Setting::Mode(controller));
        if mode > 2 {
            return Err(trf(
                "Choose a controller for fan {0}.",
                &[&controller.number()],
            ));
        }
        if mode != 0 && !(0..=20).contains(&settings.get(Setting::Source(controller))) {
            return Err(trf("Select a source for fan {0}.", &[&controller.number()]));
        }
        if mode == 2 {
            let mut previous = None;
            for point in CurvePoint::all() {
                let temperature = settings.get(Setting::CurveTemperature(controller, point));
                if previous.is_some_and(|last| temperature <= last) {
                    return Err(trf(
                        "Each curve temperature for fan {0} must be higher than the previous one.",
                        &[&controller.number()],
                    ));
                }
                previous = Some(temperature);
            }
        }
        if switched {
            let risky = |setting| pump_risk(setting, settings.get(setting)).is_some();
            low |= risky(Setting::MinimumPower(fan))
                || risky(Setting::HoldMinimumPower(fan))
                || risky(Setting::MaximumPower(fan))
                || risky(Setting::FallbackPower(fan))
                || (mode == 0 && risky(Setting::PowerPreset(controller)))
                || (mode == 2
                    && CurvePoint::all().any(|p| risky(Setting::CurvePower(controller, p))));
        }
    }
    Ok(Preview {
        settings,
        low,
        outputs,
    })
}

pub fn checked(
    before: &Settings,
    changes: &[SettingChange],
    allow_low: bool,
) -> Result<Settings, String> {
    let review = preview(before, changes)?;
    if review.low && !allow_low {
        return Err(tr(
            "These changes could stop a pump or run it below 20 %. Check the affected outputs.",
        ));
    }
    if review.settings == *before {
        return Err(tr("The device already holds these values."));
    }
    Ok(review.settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::quadro::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    fn settings() -> Settings {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 3;
        bytes[3] = 29;
        bytes[512] = 0xa5;
        seal_report(&mut bytes);
        let mut before = Settings::from_report(&bytes).unwrap();
        for fan in Fan::all() {
            before.set(Setting::MaximumPower(fan), 10000).unwrap();
            before.set(Setting::PowerPreset(fan), 5000).unwrap();
        }
        before
    }

    fn change(name: &str, value: i32) -> SettingChange {
        SettingChange {
            name: name.into(),
            value,
        }
    }

    #[test]
    fn editing_and_undoing_a_preset_preserves_the_bus_address_and_every_other_byte() {
        let before = settings();
        let after = checked(&before, &[change("fan1.power", 5600)], false).unwrap();
        assert_eq!(after.aquabus_address(), 29);
        assert_eq!(after.as_report()[512], 0xa5);
        assert_eq!(Settings::from_report(after.as_report()).unwrap(), after);
        assert_eq!(before.differences(&after).len(), 1);
        assert_eq!(
            checked(&after, &changes(&after, &before), false).unwrap(),
            before
        );
    }

    #[test]
    fn a_change_that_can_stop_a_pump_needs_confirmation_even_through_a_follower() {
        let before = settings();
        let link = change("fan2.mode", 3);
        assert!(checked(&before, std::slice::from_ref(&link), false).is_err());
        let linked = checked(&before, &[link], true).unwrap();
        let low = change("fan1.power", 1999);
        let review = preview(&linked, std::slice::from_ref(&low)).unwrap();
        assert!(review.low);
        assert_eq!(
            review
                .outputs
                .iter()
                .map(|f| f.number())
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(checked(&linked, &[low], false).is_err());
        assert!(checked(&linked, &[change("fan1.mode", 4)], true).is_err());
    }

    #[test]
    fn even_with_low_power_allowed_bad_limits_sources_and_curves_are_refused() {
        let before = settings();
        for changes in [
            vec![change("fan1.mode", 3)],
            vec![change("fan3.mode", 1), change("fan3.source", 65535)],
            vec![change("fan2.mode", 2)],
            vec![
                change("fan1.maximum-power", 5000),
                change("fan1.minimum-power", 6000),
            ],
            vec![change("fan4.power", 10001)],
            vec![change("fan2.power", 0), change("fan2.power", 3000)],
        ] {
            assert!(checked(&before, &changes, true).is_err());
        }
    }
}
