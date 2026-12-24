use std::collections::BTreeSet;

use coldplate_i18n::{tr, trf, trn};

use super::facts::{Facts, Role, Why};
use super::plan::{least, minutes, plan};
use super::{
    AQUAERO, AQUASTREAM_XT, Called, D5_NEXT, FARBWERK_360, HIGH_FLOW, LEAKSHIELD, OCTO, QUADRO,
    VISION, word,
};
use crate::ask::output;

pub(crate) fn time(f: &Facts) -> String {
    let minutes = minutes(f);
    trn(
        "About {n} minute",
        "About {n} minutes",
        minutes as usize,
        &[],
    )
}

fn powers(f: &Facts) -> String {
    let (fans, pumps) = least(f);
    if fans == pumps {
        return trf(
            "Fans and pumps run in steps, holds and jumps between {0} and 100 %.",
            &[&(fans / 100)],
        );
    }
    // i18n: {0} is the lowest power of the fans in percent, {1} that of the pumps
    trf(
        "Fans run in steps, holds and jumps between {0} and 100 %. Pumps run between {1} and 100 %.",
        &[&(fans / 100), &(pumps / 100)],
    )
}

fn change(f: &Facts, name: &str) -> Option<String> {
    let water = f.product == D5_NEXT;
    Some(match (name, f.product) {
        ("drives", _) => tr("Each output runs at 100 % for ten seconds, one after the other."),
        ("expiry", _) => tr(
            "One fan follows a software sensor. Then the sensor goes silent, and the device has to bring the fan to 100 % by itself.",
        ),
        ("steps", AQUAERO) => tr("One fan runs in steps between 60 and 100 %."),
        ("steps", AQUASTREAM_XT) => {
            tr("The fan runs in steps between 60 and 100 %. The pump keeps its speed.")
        }
        ("steps", _) => powers(f),
        ("boost", _) => tr("The fans start from a standstill with the start boost."),
        ("control", _) if water && f.fan().is_none() => {
            tr("The pump follows the water temperature.")
        }
        ("control", _) if water => tr("The fan and the pump follow the water temperature."),
        ("control", _) => tr("One fan follows a curve, a target temperature and another fan."),
        ("override", _) => tr("One fan runs with overrides."),
        ("store", HIGH_FLOW) => tr("Two settings change. Then your own settings are saved again."),
        ("store", _) if f.overridden() => tr("One fan gets three fixed powers."),
        ("store", _) => {
            tr("One fan gets three fixed powers. Then your own settings are saved again.")
        }
        ("name", _) => {
            tr("Three names of software sensors change. Then your own names are saved again.")
        }
        ("offset", _) => tr("A temperature offset changes by 1 °C for a few seconds."),
        ("flow", _) => tr("The flow correction changes for a few seconds."),
        ("limits", _) => tr("The limit of an alarm that is switched off changes a little."),
        ("range", FARBWERK_360) => tr(
            "Temperature offsets, one brightness and one light effect change for a few seconds each.",
        ),
        ("range", _) => {
            tr("A few unusual values and light effects are stored for three seconds each.")
        }
        ("preset", _) => tr("A preset that no output uses gets three values."),
        ("sensor", _) => tr("Software sensor 8 gets a temperature for half a minute."),
        ("feed", _) => tr("It gets the true pump speed and flow. Its settings are not touched."),
        ("same", _) => tr("It gets its own settings again, unchanged."),
        _ => return None,
    })
}

pub(crate) fn changes(f: &Facts) -> Vec<String> {
    let mut f = f.clone();
    f.net = f.net.or(Some(true));
    let tests = plan(&f);
    let texts = tests.iter().filter_map(|t| change(&f, t.name));
    let mut seen = BTreeSet::new();
    texts.filter(|t| seen.insert(t.clone())).collect()
}

pub(crate) fn pump_stop(f: &Facts, n: usize) -> String {
    trf(
        "{0}: the pump stops for ten seconds while you watch. Then it runs at 100 %.",
        &[&output(f.product, n)],
    )
}

fn known(f: &Facts) -> bool {
    matches!(
        f.product,
        OCTO | QUADRO
            | D5_NEXT
            | HIGH_FLOW
            | AQUAERO
            | AQUASTREAM_XT
            | LEAKSHIELD
            | FARBWERK_360
            | VISION
    )
}

pub(crate) fn left_out(f: &Facts) -> Vec<String> {
    let mut f = f.clone();
    let failed = f.net == Some(false);
    f.net = f.net.or(Some(true));
    let mut lines = Vec::new();
    if !known(&f) {
        return vec![tr(
            "This device is only read. Coldplate knows no safe change for it.",
        )];
    }
    if let Some(why) = f.unknown() {
        return vec![why];
    }
    let lanes = f.lanes();
    let because = |why| lanes.iter().any(|l| l.why == Some(why));
    if because(Why::Aquabus) {
        lines.push(tr(
            "An aquaero controls the outputs of this device, so they are not tested.",
        ));
    }
    for (n, lane) in lanes.iter().enumerate() {
        let name = output(f.product, n);
        match lane.why {
            Some(Why::NoSpeed) if f.called(n) == Called::Empty => {}
            Some(Why::NoSpeed) => lines.push(trf(
                "{0} showed no speed at 100 %, so it gets no steps.",
                &[&name],
            )),
            Some(Why::SpeedAlarm) => lines.push(trf(
                "{0} does not run slower, because its speed alarm is on.",
                &[&name],
            )),
            None if f.called(n) == Called::Shared => lines.push(trf(
                "{0}: the pump test is left out, because the speed shown may be that of a fan.",
                &[&name],
            )),
            _ => {}
        }
    }
    if because(Why::HiddenAlarms) {
        lines.push(tr(
            "Coldplate cannot read the alarms of a QUADRO. One may be switched on, so its outputs keep at least 60 % and do not run slower than before.",
        ));
    }
    if because(Why::FlowAlarm) {
        lines.push(tr("Pumps do not run slower, because a flow alarm is on."));
    }
    if because(Why::WarmAlarm) {
        lines.push(tr(
            "Nothing runs slower, because a temperature is close to the limit of an alarm.",
        ));
    }
    if let Some(power) = f.flow_floor {
        lines.push(trf(
            "The flow was too low when the pumps ran slower, so they then kept at least {0} %.",
            &[&(power / 100)],
        ));
    }
    let tested = lanes.iter().any(|l| l.role != Role::Still);
    let no_fan = tested && f.singles().is_empty();
    if tested && failed {
        lines.push(tr(
            "The device did not bring the fan to 100 % by itself, so nothing went below 60 %.",
        ));
    } else if tested && f.product == D5_NEXT && f.hot().is_none() {
        lines.push(tr(
            "The device shows no water temperature, so nothing goes below 60 %.",
        ));
    } else if no_fan && f.product != D5_NEXT {
        lines.push(tr(
            "Every output is treated like a pump, so nothing goes below 60 % and the tests that need a fan are left out.",
        ));
    } else if tested && f.product != D5_NEXT && f.sensors().is_none() {
        lines.push(tr(
            "Two free software sensors are needed, so nothing goes below 60 %.",
        ));
    }
    if no_fan && f.product == D5_NEXT {
        lines.push(tr(
            "The fan output is treated like a pump, so the tests that need a fan are left out.",
        ));
    }
    if f.overridden() {
        lines.push(tr(
            "Overrides are active. Saving, names and other overrides are not tested.",
        ));
    }
    let alarms = match f.product {
        OCTO => f.flow_alarm,
        D5_NEXT => word(&f.settings, 0x320) & 4 != 0,
        HIGH_FLOW => f.settings.get(0x29B).is_some_and(|on| on & 15 != 0),
        _ => false,
    };
    if alarms {
        lines.push(tr(
            "Values that could set off an alarm you switched on do not change.",
        ));
    }
    match f.product {
        AQUAERO if f.free_preset().is_none() => {
            lines.push(tr("All presets are in use, so no preset and no fan is tested."));
        }
        AQUAERO if f.aquaero_fan().is_none() => lines.push(tr(
            "No output of the aquaero is a turning fan with a maximum of 60 % or more, so none is tested.",
        )),
        AQUASTREAM_XT if f.stream_rest().is_none() => lines.push(tr(
            "The fan is not set to manual power, so it is not tested.",
        )),
        LEAKSHIELD if !f.truth => lines.push(tr(
            "The connected devices do not show both a flow and the speed of a pump on its own output, so nothing is sent.",
        )),
        _ => {}
    }
    if f.product == AQUAERO && f.free_sensor().is_none() {
        lines.push(tr("Software sensors are in use, so none is tested."));
    }
    lines
}
