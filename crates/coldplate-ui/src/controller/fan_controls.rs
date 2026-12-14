use super::FanConfig;

use coldplate_proto::quadro;
pub(super) fn quadro(settings: &quadro::Settings, fan: quadro::Fan) -> FanConfig {
    use quadro::Setting;
    FanConfig {
        hold_min: settings.get(Setting::HoldMinimumPower(fan)) != 0,
        start_boost: settings.get(Setting::StartBoost(fan)) != 0,
        min_power: settings.get(Setting::MinimumPower(fan)),
        max_power: settings.get(Setting::MaximumPower(fan)),
        fallback: settings.get(Setting::FallbackPower(fan)),
        chart_max: settings.get(Setting::ChartMaximumSpeed(fan)),
        mode: settings.get(Setting::Mode(fan)),
        power: settings.get(Setting::PowerPreset(fan)),
        source: settings.get(Setting::Source(fan)),
        target: settings.get(Setting::TargetTemperature(fan)),
        p: settings.get(Setting::FactorP(fan)),
        i: settings.get(Setting::FactorI(fan)),
        d: settings.get(Setting::FactorD(fan)),
        reset_time: settings.get(Setting::ResetTime(fan)),
        hysteresis: settings.get(Setting::Hysteresis(fan)),
        startup: settings.get(Setting::StartupTemperature(fan)),
        ..Default::default()
    }
}

use coldplate_proto::octo;
pub(super) fn octo(settings: &octo::Settings, fan: octo::Fan) -> FanConfig {
    use octo::Setting;
    FanConfig {
        hold_min: settings.get(Setting::HoldMinimumPower(fan)) != 0,
        start_boost: settings.get(Setting::StartBoost(fan)) != 0,
        min_power: settings.get(Setting::MinimumPower(fan)),
        max_power: settings.get(Setting::MaximumPower(fan)),
        fallback: settings.get(Setting::FallbackPower(fan)),
        chart_max: settings.get(Setting::ChartMaximumSpeed(fan)),
        mode: i32::from(settings.mode(fan)),
        power: settings.get(Setting::PowerPreset(fan)),
        source: settings.get(Setting::Source(fan)),
        target: settings.get(Setting::TargetTemperature(fan)),
        p: settings.get(Setting::FactorP(fan)),
        i: settings.get(Setting::FactorI(fan)),
        d: settings.get(Setting::FactorD(fan)),
        reset_time: settings.get(Setting::ResetTime(fan)),
        hysteresis: settings.get(Setting::Hysteresis(fan)),
        startup: settings.get(Setting::StartupTemperature(fan)),
        ..Default::default()
    }
}
