//! Which changes of a whole LED record a QUADRO gets.
//! Every bit, word and range here was recorded on a virtual QUADRO, firmware 1034,
//! with three exceptions. The ends a curve gets without a source are the OCTO's. A source switch that is
//! already on may go off while no source is chosen, as on the OCTO. The two filter bytes were seen to change
//! on Single colour, Bar graph and Sound bars, and are taken to be the same for the other effects.

use std::ops::RangeInclusive;

use coldplate_proto::octo::{
    Curve, Effect, FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE, HUE_STEPS, LED_SOURCE_NONE,
    LedRecord, Limits, STRIP_LEDS,
};
use coldplate_proto::quadro::{LedController, Settings, SingleColour};

use crate::hex;
use crate::i18n::{tr, tr_later, trf};
use crate::rgbpx::{self, Control, REVERSE, REVERSE_ROTATION};

/// Temperatures 1 to 4, flow, software sensors 1 to 16, then speed and output of fans 1 to 4.
/// The next code is sound.
pub const SOURCES: RangeInclusive<i32> = 0..=0x1C;
/// How strongly rising and falling values of a source are filtered.
pub const ATTENUATION: RangeInclusive<i32> = 1..=100;
/// The lowest and the highest value of a bar graph, whatever its source.
pub const BAR_ENDS: RangeInclusive<i32> = -1000..=9000;
const PEAK_HOLD: usize = 7;

/// Effects that follow sound or the screen stay on the device as they are.
pub fn editable(effect: Effect) -> bool {
    !effect.follows_sound() && !effect.follows_screen()
}

pub fn controls(effect: Effect) -> Vec<Control> {
    if !editable(effect) {
        return Vec::new();
    }
    let sliders = match effect {
        Effect::Scanner | Effect::Laser | Effect::Wave => 3,
        Effect::Rain | Effect::Snowfall | Effect::Stardust => 4,
        _ => usize::MAX,
    };
    let mut controls = rgbpx::controls(effect);
    controls.retain(|control| !matches!(control, Control::Slider(word, ..) if *word >= sliders));
    if effect == Effect::BarGraph {
        controls.push(Control::Switch(0x08, REVERSE));
        controls.push(Control::Switch(0x10, REVERSE_ROTATION));
        controls.push(Control::Slider(
            PEAK_HOLD,
            tr_later("Peak hold time"),
            0,
            100,
        ));
    }
    controls
}

/// The switches that appear with a data source, for the effects where their bits were recorded.
pub fn source_flags(effect: Effect) -> i32 {
    match effect {
        Effect::SingleColour | Effect::Breathing => {
            FLAG_SPEED_BY_SOURCE | FLAG_BRIGHTNESS_BY_SOURCE
        }
        Effect::BarGraph | Effect::ColourSwitch => FLAG_SPEED_BY_SOURCE,
        _ => 0,
    }
}

fn on_strip(record: &LedRecord) -> bool {
    record.strip == 0
        && record.led_count > 0
        && i32::from(record.first_led) + i32::from(record.led_count) <= STRIP_LEDS
}

/// The values the ends of a curve take, whatever the unit of its source.
const CURVE_ENDS: RangeInclusive<i16> = -10000..=10000;

/// What choosing a source writes at the ends of both curves. A software sensor may have any unit.
fn source_ends(source: i32) -> &'static [(i16, i16)] {
    const PERCENT: (i16, i16) = (0, 100);
    const FLOW: (i16, i16) = (0, 300);
    const NO_UNIT: (i16, i16) = (0, 1000);
    const RPM: (i16, i16) = (0, 2500);
    const TEMPERATURE: (i16, i16) = (20, 70);
    match source {
        0..=3 => &[TEMPERATURE],
        4 => &[FLOW],
        5..=20 => &[PERCENT, FLOW, NO_UNIT, RPM, TEMPERATURE],
        0x15..=0x1C if source % 2 == 1 => &[RPM],
        0x15..=0x1C => &[PERCENT],
        // Without a source, as on the OCTO.
        _ => &[NO_UNIT],
    }
}

/// `shown` holds the lowest and the highest output if the page has fields for this curve.
/// `reset` lists the ends a newly chosen source writes, also where they are not shown.
fn curve_allowed(from: Curve, to: Curve, shown: Option<Curve>, reset: &[(i16, i16)]) -> bool {
    let ends = (to.from, to.to);
    let same_outputs = (from.at_from, from.at_to) == (to.at_from, to.at_to);
    let end = |old: i16, new: i16| old == new || CURVE_ENDS.contains(&new);
    // An end set beyond the other one changes places with it, and so do their outputs.
    let typed = shown.is_some_and(|full| {
        let output = |old: u8, new: u8| old == new || (full.at_from..=full.at_to).contains(&new);
        to.from <= to.to
            && end(from.from, to.from)
            && end(from.to, to.to)
            && output(from.at_from, to.at_from)
            && output(from.at_to, to.at_to)
    });
    typed || (same_outputs && ((from.from, from.to) == ends || reset.contains(&ends)))
}

fn attenuation_allowed(old: u8, new: u8) -> bool {
    old == new || ATTENUATION.contains(&i32::from(new))
}

/// A gradient repeats its last limit and colour in the slots behind them when a limit is added.
fn gradient_grew(effect: Effect, limits: Limits, old: &[i16], new: &[i16]) -> bool {
    effect == Effect::ColourGradient && new[limits.count] > old[limits.count]
}

/// Whether the limits in use rise from the lowest to the highest value and the others stay.
/// So an end that passes a limit has to take it along.
fn limits_allowed(effect: Effect, limits: Limits, old: &LedRecord, new: &LedRecord) -> bool {
    let (old, new) = (&old.parameters, &new.parameters);
    let slots = limits.first..limits.first + limits.most;
    let all = |words: &[i16]| {
        [limits.count, limits.minimum, limits.maximum]
            .into_iter()
            .chain(slots.clone())
            .map(|index| words[index])
            .collect::<Vec<_>>()
    };
    if all(old) == all(new) {
        return true;
    }
    let Some(count) = usize::try_from(new[limits.count])
        .ok()
        .filter(|count| (1..=limits.most).contains(count))
    else {
        return false;
    };
    let spare = limits.first + count..slots.end;
    let rising = new[limits.first..spare.start].is_sorted()
        && new[limits.minimum] <= new[limits.first]
        && new[spare.start - 1] <= new[limits.maximum];
    let repeated = gradient_grew(effect, limits, old, new)
        && new[spare.clone()]
            .iter()
            .all(|limit| *limit == new[spare.start - 1]);
    rising && (repeated || old[spare.clone()] == new[spare])
}

/// Whether `new` differs from `old`, which has the same effect, only where the page has a control.
fn edited(effect: Effect, old: &LedRecord, new: &LedRecord) -> bool {
    let (mut flags, mut words, mut colours) = (source_flags(effect), 0u16, 0u8);
    let mut in_range = true;
    let mut word = |index: usize, low: i32, high: i32| {
        words |= 1 << index;
        in_range &= new.parameters[index] == old.parameters[index]
            || (low..=high).contains(&i32::from(new.parameters[index]));
    };
    let in_use = |count: usize| usize::try_from(new.parameters[count]).unwrap_or(0);
    let mut colours_from = |first: usize, count: usize| {
        (first..new.colours.len())
            .take(count)
            .for_each(|index| colours |= 1 << index);
    };
    let mut limits_ok = true;
    let mut last_colour = None;
    for control in controls(effect) {
        match control {
            Control::Slider(index, _, low, high) => word(index, low, high),
            Control::Switch(mask, _) => flags |= mask,
            Control::Colour(index, _) => colours_from(index, 1),
            Control::Colours => {
                let Some(list) = effect.colour_list() else {
                    continue;
                };
                word(list.count, 1, (new.colours.len() - list.first) as i32);
                colours_from(list.first, in_use(list.count));
            }
            Control::Limits => {
                let Some(limits) = effect.limits() else {
                    continue;
                };
                limits_ok = limits_allowed(effect, limits, old, new);
                if effect == Effect::BarGraph {
                    word(limits.minimum, *BAR_ENDS.start(), *BAR_ENDS.end());
                    word(limits.maximum, *BAR_ENDS.start(), *BAR_ENDS.end());
                }
                for index in std::iter::once(limits.count)
                    .chain(limits.first..)
                    .take(limits.most + 1)
                {
                    word(index, i16::MIN.into(), i16::MAX.into());
                }
                colours_from(limits.first_colour, in_use(limits.count) + 1);
                if gradient_grew(effect, limits, &old.parameters, &new.parameters) {
                    last_colour = Some(limits.first_colour + in_use(limits.count));
                }
            }
        }
    }
    let new_source = old.source != new.source;
    let reset = if new_source {
        source_ends(new.source.into())
    } else {
        &[]
    };
    let start = effect.defaults(0, 0, 1);
    let curve = |old, new, flag, full| {
        let shown = (source_flags(effect) & flag != 0).then_some(full);
        curve_allowed(old, new, shown, reset)
    };
    if i32::from(new.source) == LED_SOURCE_NONE {
        // Without a source nothing follows it, so a switch that is on may go off, but none on.
        flags |= i32::from(old.flags) & (FLAG_SPEED_BY_SOURCE | FLAG_BRIGHTNESS_BY_SOURCE);
    }
    in_range
        && limits_ok
        && i32::from(old.flags ^ new.flags) & !flags == 0
        && (!new_source
            || SOURCES.contains(&i32::from(new.source))
            || i32::from(new.source) == LED_SOURCE_NONE)
        && attenuation_allowed(old.rising, new.rising)
        && attenuation_allowed(old.falling, new.falling)
        && curve(old.speed, new.speed, FLAG_SPEED_BY_SOURCE, start.speed)
        && curve(
            old.brightness,
            new.brightness,
            FLAG_BRIGHTNESS_BY_SOURCE,
            start.brightness,
        )
        && (0..new.parameters.len())
            .all(|n| words & 1 << n != 0 || old.parameters[n] == new.parameters[n])
        && (0..new.colours.len()).all(|n| {
            old.colours[n] == new.colours[n]
                || last_colour.is_some_and(|last| n > last && new.colours[last] == new.colours[n])
                || (colours & 1 << n != 0 && i32::from(new.colours[n].hue) < HUE_STEPS)
        })
}

/// Checks a new record for `led` and puts it into the settings. All other bytes stay.
pub fn with_record(
    before: &Settings,
    led: LedController,
    new: &LedRecord,
) -> Result<Settings, String> {
    let old = before.led(led);
    let place = |record: &LedRecord| LedRecord {
        first_led: new.first_led,
        led_count: new.led_count,
        ..record.clone()
    };
    if old == *new {
        return Err(tr(
            "The device already holds these settings. Nothing written.",
        ));
    }
    if [LedRecord::removed(0), SingleColour::empty_slot()].contains(new) {
        return Ok(before.with_led(led, new));
    }
    if !on_strip(new) {
        return Err(trf(
            "Keep LED controller {0} within LEDs 1 to 90.",
            &[&led.number()],
        ));
    }
    let moved = old.present() && old.strip == 0 && place(&old) == *new;
    let effect = new.known_effect().filter(|effect| editable(*effect));
    let allowed = moved
        || effect.is_some_and(|effect| {
            // The same effect goes on from what is on the device, any other starts afresh.
            if old.present() && old.effect == new.effect {
                return old.strip == 0 && edited(effect, &old, new);
            }
            edited(
                effect,
                &effect.defaults(0, new.first_led, new.led_count),
                new,
            ) || (!old.present()
                && LedController::all().any(|other| place(&before.led(other)) == *new))
        });
    if !allowed {
        return Err(tr("This RGBpx effect or source cannot be edited."));
    }
    Ok(before.with_led(led, new))
}

/// The settings with one controller's record replaced, both records as hex.
/// `previous` is what an undo brings back. Its record is taken as it was.
pub fn replaced(
    now: &Settings,
    controller: u8,
    [before, after]: [&str; 2],
    previous: Option<&Settings>,
) -> Result<Settings, String> {
    let record = |text: &str| LedRecord::parse(&hex::decode(text)?);
    let refused = || tr("This RGBpx effect or source cannot be edited.");
    let led = LedController::from_number(usize::from(controller)).ok_or_else(refused)?;
    let before = record(before).ok_or_else(refused)?;
    let after = record(after).ok_or_else(refused)?;
    if now.led(led) != before {
        return Err(tr(
            "The LED controller changed in the meantime. Read the settings again.",
        ));
    }
    if after != before && previous.is_some_and(|previous| previous.led(led) == after) {
        return Ok(now.with_led(led, &after));
    }
    with_record(now, led, &after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::LED_RECORD_LEN;
    use coldplate_proto::quadro::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    /// Effect, flags, curves, words and colours as the Windows software wrote them, from byte 3 on.
    /// Dots were not part of a write.
    const RECORDED: [&str; 18] = [
        "020000ffff0a0f000000640164000000640164003c0050000500140000000000000000..................80",
        "030000ffff0a0f0000006401640000006400ff0032006400000000................................0000ffff",
        "130000................0164........00ff0023000a0005005a0019............................000000ff0100ffff",
        "0c0000................0164........00ff001e0032001900000000............................0100ffff",
        "050004................0164........00ff00280002000000000000............................0000ffff0100ffff0200ffff",
        "040006................0164........00ff00280001000000000000............................0000000f0000ffff",
        "0b0000................0064........00ff001e0028000100020050............................0000ffff0100ffff",
        "070000................0164........00ff0019001e0002000a0005............................0000000f0000ffff0400ffff",
        "080000................0064........00ff00190028001400000000............................0000000f0000ffff0200ffff",
        "090000................0064........00ff00190028001400000000............................0000000f0200ffff0400ffff",
        "0a0000................0064........00ff00190028001400010000............................0000000f0000ffff",
        "0e0000................0164........00ff00320000000000000000............................00c8c81900c8ff960078ffff",
        "0f0000................0164........00ff002800040019001e0000............................00000001007800ff",
        "100010................0164........00ff00320003000a000f0000............................00000001007800ff",
        "110000................0164........00ff00190003003c000f0000............................00000001007800ff",
        "120000ffff......00006400ff0000006400ff00010000001900320064006400640064................0000ffff00ffffff0200ffff0300ffff0400ffff0500ffff",
        "0d0006................0064........00ff00000064000000010032006400c80000................00000005000000ff0000ffff00ffffff0200ffff0500ffff",
        "210007ffff0a0f..00006400640000006400ff000003e80000000300fa01f402ee0000................00000000000000050000ffff0200ffff0400ffff008000ff",
    ];

    fn led(number: usize) -> LedController {
        LedController::from_number(number).unwrap()
    }

    fn settings() -> Settings {
        let mut bytes = vec![0x5A; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[1..3].copy_from_slice(&[0, 3]);
        for slot in bytes[0x18d..]
            .as_chunks_mut::<LED_RECORD_LEN>()
            .0
            .iter_mut()
            .take(8)
        {
            slot.copy_from_slice(&LedRecord::removed(0).to_bytes());
        }
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    fn holding(record: &LedRecord) -> Settings {
        settings().with_led(led(1), record)
    }

    fn changed(effect: Effect, change: impl Fn(&mut LedRecord)) -> Vec<(usize, u8, u8)> {
        let old = effect.defaults(0, 0, 15);
        let before = holding(&old);
        let mut new = old.clone();
        change(&mut new);
        let after = with_record(&before, led(1), &new).unwrap();
        let texts = [&new, &old].map(|record| hex::encode(&record.to_bytes()));
        let back = replaced(
            &after,
            1,
            texts.each_ref().map(String::as_str),
            Some(&before),
        );
        assert_eq!(back.unwrap(), before);
        before.as_report()[..SETTINGS_REPORT_LEN - 2]
            .iter()
            .zip(after.as_report())
            .enumerate()
            .filter(|(_, (old, new))| old != new)
            .map(|(at, (old, new))| (at, *old, *new))
            .collect()
    }

    #[test]
    fn each_effect_starts_with_the_recorded_bytes() {
        let mut seen = Vec::new();
        for text in RECORDED {
            let code = u8::from_str_radix(&text[..2], 16).unwrap();
            let effect = Effect::from_code(code).unwrap();
            let after = with_record(&settings(), led(3), &effect.defaults(0, 0, 15)).unwrap();
            let start = 0x18d + 2 * LED_RECORD_LEN + 3;
            for (at, pair) in text.as_bytes().chunks(2).enumerate() {
                if pair != b".." {
                    let pair = std::str::from_utf8(pair).unwrap();
                    let wanted = u8::from_str_radix(pair, 16).unwrap();
                    assert_eq!(
                        after.as_report()[start + at],
                        wanted,
                        "{effect:?} byte {at}"
                    );
                }
            }
            seen.push(effect);
        }
        let missing: Vec<_> = Effect::ALL
            .into_iter()
            .filter(|effect| editable(*effect) && !seen.contains(effect))
            .collect();
        assert_eq!(missing, [Effect::SingleColour]);
    }

    #[test]
    fn a_control_changes_only_its_recorded_bytes() {
        use Effect::*;
        assert_eq!(
            changed(Breathing, |r| r.parameters[3] = 30),
            [(0x1AA, 0x14, 0x1E)]
        );
        assert_eq!(changed(Scanner, |r| r.flags |= 0x80), [(0x192, 0, 0x80)]);
        assert_eq!(changed(Snowfall, |r| r.parameters[1] = 1), [(0x1A6, 3, 1)]);
        assert_eq!(changed(BarGraph, |r| r.flags |= 0x08), [(0x192, 6, 0x0E)]);
        assert_eq!(changed(BarGraph, |r| r.flags |= 0x10), [(0x192, 6, 0x16)]);
        assert_eq!(changed(BarGraph, |r| r.flags |= 0x4000), [(0x191, 0, 0x40)]);
        assert_eq!(
            changed(BarGraph, |r| r.parameters[4] = 51),
            [(0x1AC, 0x32, 0x33)]
        );
        assert_eq!(
            changed(ColourSwitch, |r| r.parameters[2] = 100),
            [(0x1A8, 0x19, 0x64)]
        );
        assert_eq!(
            changed(SingleColour, |r| r.flags |= 0x8000),
            [(0x191, 0, 0x80)]
        );
        assert_eq!(
            changed(SingleColour, |r| r.speed.from = 40),
            [(0x198, 0, 0x28)]
        );
        assert_eq!(
            changed(SingleColour, |r| r.speed.to = 40),
            [(0x19A, 0x64, 0x28)]
        );
        assert_eq!(
            changed(BarGraph, |r| {
                r.source = 2;
                (r.speed.from, r.speed.to) = (20, 70);
                (r.brightness.from, r.brightness.to) = (20, 70);
            }),
            [
                (0x193, 0xFF, 0),
                (0x194, 0xFF, 2),
                (0x198, 0, 0x14),
                (0x19A, 0x64, 0x46),
                (0x19E, 0, 0x14),
                (0x1A0, 0x64, 0x46),
            ]
        );
        assert_eq!(
            changed(Blinking, |r| assert!(r.add_colour())),
            [(0x1A6, 1, 2), (0x1C5, 0, 0xFF), (0x1C6, 0, 0xFF)]
        );
        assert_eq!(changed(Wave, |r| r.first_led = 75), [(0x18E, 0, 75)]);
    }

    #[test]
    fn each_kind_of_source_writes_the_recorded_bytes() {
        // Controller 6, one choice after the other: source at 0x2F1, limits at 0x2F5 and 0x2FB.
        let steps = [
            ([0, 0x04], [0, 0, 0x01, 0x2C]),
            ([0, 0x05], [0, 0x14, 0, 0x46]),
            ([0, 0x15], [0, 0, 0x09, 0xC4]),
            ([0, 0x16], [0, 0, 0, 0x64]),
            ([0, 0x17], [0, 0, 0x09, 0xC4]),
            ([0, 0x1C], [0, 0, 0, 0x64]),
            ([0, 0x07], [0, 0, 0x03, 0xE8]),
        ];
        let mut record = Effect::Blinking.defaults(0, 0, 15);
        (record.speed.to, record.brightness.to) = (1000, 1000);
        let mut before = settings().with_led(led(6), &record);
        for (source, limits) in steps {
            record.source = u16::from_be_bytes(source);
            for curve in [&mut record.speed, &mut record.brightness] {
                curve.from = i16::from_be_bytes([limits[0], limits[1]]);
                curve.to = i16::from_be_bytes([limits[2], limits[3]]);
            }
            let after = with_record(&before, led(6), &record).unwrap();
            let mut wanted = before.as_report()[..SETTINGS_REPORT_LEN - 2].to_vec();
            wanted[0x2F1..0x2F3].copy_from_slice(&source);
            wanted[0x2F5..0x2F9].copy_from_slice(&limits);
            wanted[0x2FB..0x2FF].copy_from_slice(&limits);
            assert_eq!(after.as_report()[..SETTINGS_REPORT_LEN - 2], wanted);
            before = after;
        }
    }

    #[test]
    fn attenuation_peak_hold_and_curve_outputs_write_the_recorded_bytes() {
        use Effect::*;
        assert_eq!(
            changed(SingleColour, |r| r.rising = 11),
            [(0x195, 0x0A, 0x0B)]
        );
        assert_eq!(
            changed(SingleColour, |r| r.falling = 16),
            [(0x196, 0x0F, 0x10)]
        );
        for effect in Effect::ALL.into_iter().filter(|effect| editable(*effect)) {
            for value in [1, 100] {
                changed(effect, |r| (r.rising, r.falling) = (value, value));
            }
        }
        assert_eq!(changed(BarGraph, |r| r.flags |= 0x20), [(0x192, 6, 0x26)]);
        assert_eq!(changed(BarGraph, |r| r.parameters[7] = 1), [(0x1B2, 0, 1)]);
        assert_eq!(
            changed(SingleColour, |r| r.speed.at_to = 0xBF),
            [(0x19C, 0xFF, 0xBF)]
        );
        assert_eq!(
            changed(SingleColour, |r| r.speed.at_from = 0x42),
            [(0x19B, 0, 0x42)]
        );
        // The left end was pulled past the right one: the ends and their outputs changed places.
        assert_eq!(
            changed(SingleColour, |r| {
                r.speed = Curve {
                    from: 100,
                    to: 200,
                    at_from: 0xFF,
                    at_to: 0,
                };
            }),
            [
                (0x198, 0, 0x64),
                (0x19A, 0x64, 0xC8),
                (0x19B, 0, 0xFF),
                (0x19C, 0xFF, 0),
            ]
        );
        assert_eq!(
            changed(SingleColour, |r| (r.speed.from, r.speed.to) =
                (-10_000, 10_000)),
            [
                (0x197, 0, 0xD8),
                (0x198, 0, 0xF0),
                (0x199, 0, 0x27),
                (0x19A, 0x64, 0x10),
            ]
        );
    }

    #[test]
    fn the_ends_of_a_bar_take_a_limit_along_as_recorded() {
        let mut record = Effect::BarGraph.defaults(0, 0, 15);
        let mut before = holding(&record);
        // Left end at 0x1A3, right end at 0x1A5, first limit at 0x1AB, one write after the other.
        for (left, right, limit) in [
            (0, 5001, 50),
            (0, 3000, 50),
            (-1, 3000, 50),
            (500, 3000, 500),
            (0, 3000, 500),
            (0, 200, 200),
            (0, 80, 80),
            (-1000, 80, 80),
            (-1000, 9000, 80),
        ] {
            (
                record.parameters[0],
                record.parameters[1],
                record.parameters[4],
            ) = (left, right, limit);
            let after = with_record(&before, led(1), &record).unwrap();
            let mut wanted = before.as_report()[..SETTINGS_REPORT_LEN - 2].to_vec();
            wanted[0x1A3..0x1A5].copy_from_slice(&left.to_be_bytes());
            wanted[0x1A5..0x1A7].copy_from_slice(&right.to_be_bytes());
            wanted[0x1AB..0x1AD].copy_from_slice(&limit.to_be_bytes());
            assert_eq!(after.as_report()[..SETTINGS_REPORT_LEN - 2], wanted);
            before = after;
        }
        let start = Effect::BarGraph.defaults(0, 0, 15);
        for (left, right) in [(-1001, 100), (0, 9001), (101, 100), (60, 100), (0, 40)] {
            let mut new = start.clone();
            (new.parameters[0], new.parameters[1]) = (left, right);
            assert!(with_record(&holding(&start), led(1), &new).is_err());
        }
        for value in [-1, 101] {
            let mut new = start.clone();
            new.parameters[7] = value;
            assert!(with_record(&holding(&start), led(1), &new).is_err());
        }
    }

    #[test]
    fn a_source_switch_works_only_where_its_bit_was_recorded() {
        for effect in Effect::ALL.into_iter().filter(|effect| editable(*effect)) {
            let mut start = effect.defaults(0, 0, 15);
            start.source = 0;
            for flag in [FLAG_SPEED_BY_SOURCE, FLAG_BRIGHTNESS_BY_SOURCE] {
                let mut new = start.clone();
                new.flags |= flag as u16;
                let known = match effect {
                    Effect::SingleColour | Effect::Breathing => true,
                    Effect::BarGraph | Effect::ColourSwitch => flag == FLAG_SPEED_BY_SOURCE,
                    _ => false,
                };
                let written = with_record(&holding(&start), led(1), &new);
                assert_eq!(written.is_ok(), known, "{effect:?} {flag:#x}");
                // Set in the Windows software, it stays, and goes with the source.
                let mut other = new.clone();
                other.rising = 20;
                assert!(with_record(&holding(&new), led(1), &other).is_ok());
                other.source = LED_SOURCE_NONE as u16;
                other.flags = start.flags;
                assert!(with_record(&holding(&new), led(1), &other).is_ok());
            }
        }
        let start = Effect::BarGraph.defaults(0, 0, 15);
        let mut new = start.clone();
        new.brightness.at_to = 100;
        assert!(with_record(&holding(&start), led(1), &new).is_err());
    }

    #[test]
    fn a_limit_of_a_gradient_goes_and_comes_back_as_recorded() {
        let start = Effect::ColourGradient.defaults(0, 0, 15);
        let mut fewer = start.clone();
        assert!(fewer.remove_limit());
        let after = with_record(&holding(&start), led(1), &fewer).unwrap();
        let report = after.as_report();
        assert_eq!(report[0x1AA..0x1AF], [2, 1, 0xF4, 2, 0xEE]);
        assert_eq!((report[0x1C3], report[0x1C7]), (2, 4));
        assert_eq!(report[0x1CB..0x1CE], [0, 0x80, 0]);
        let mut again = fewer.clone();
        assert!(again.add_limit());
        let after = with_record(&after, led(1), &again).unwrap();
        let report = after.as_report();
        assert_eq!(report[0x1AA..0x1AF], [3, 0, 0xFA, 1, 0xF4]);
        assert_eq!((report[0x1C7], report[0x1C8]), (2, 0));
        assert_eq!(report[0x1CB..0x1CE], [4, 0, 0xFF]);
    }

    #[test]
    fn every_editable_effect_can_be_added_changed_copied_and_removed() {
        for effect in Effect::ALL.into_iter().filter(|effect| editable(*effect)) {
            let empty = settings();
            let one = with_record(&empty, led(8), &effect.defaults(0, 75, 15)).unwrap();
            let two = with_record(&one, led(1), &one.led(led(8))).unwrap();
            assert_eq!(two.led(led(1)), one.led(led(8)), "{effect:?}");
            let next = Effect::ALL
                .into_iter()
                .find(|other| editable(*other) && *other != effect)
                .unwrap();
            let other = with_record(&one, led(8), &next.defaults(0, 75, 15)).unwrap();
            assert_eq!(other.led(led(8)).known_effect(), Some(next));
            assert_eq!(
                with_record(&one, led(8), &LedRecord::removed(0)).unwrap(),
                empty
            );
        }
    }

    #[test]
    fn what_was_not_recorded_is_refused() {
        let start = Effect::Scanner.defaults(0, 0, 15);
        let before = holding(&start);
        let refused = |change: &dyn Fn(&mut LedRecord)| {
            let mut new = start.clone();
            change(&mut new);
            assert!(with_record(&before, led(1), &new).is_err(), "{new:?}");
        };
        refused(&|_| ());
        refused(&|r| r.strip = 1);
        refused(&|r| r.led_count = 0);
        refused(&|r| (r.first_led, r.led_count) = (80, 11));
        refused(&|r| r.parameters[0] = 101);
        refused(&|r| r.parameters[3] = 1);
        refused(&|r| r.flags = 0x0100);
        refused(&|r| r.source = 0x1D);
        refused(&|r| r.rising = 0);
        refused(&|r| r.falling = 101);
        refused(&|r| r.speed.at_to = 99);
        refused(&|r| r.colours[1].hue = 1536);
        refused(&|r| r.colours[5].hue = 1);
        refused(&|r| r.effect = 0x30);
        for effect in Effect::ALL.into_iter().filter(|effect| !editable(*effect)) {
            refused(&|r| *r = effect.defaults(0, 0, 15));
        }
    }

    #[test]
    fn the_same_effect_keeps_every_byte_without_a_control() {
        let refused = |old: &LedRecord, change: &dyn Fn(&mut LedRecord)| {
            let mut new = old.clone();
            change(&mut new);
            assert!(with_record(&holding(old), led(1), &new).is_err(), "{new:?}");
        };
        let accepted = |old: &LedRecord, change: &dyn Fn(&mut LedRecord)| {
            let mut new = old.clone();
            change(&mut new);
            assert!(with_record(&holding(old), led(1), &new).is_ok(), "{new:?}");
        };
        let mut scanner = Effect::Scanner.defaults(0, 0, 15);
        (scanner.rising, scanner.speed.at_to) = (11, 99);
        scanner.parameters[9] = 7;
        refused(&scanner, &|r| r.speed.at_to = 100);
        refused(&scanner, &|r| r.parameters[9] = 0);
        refused(&scanner, &|r| *r = Effect::Scanner.defaults(0, 0, 15));
        accepted(&scanner, &|r| r.parameters[0] = 30);

        let gradient = Effect::ColourGradient.defaults(0, 0, 15);
        refused(&gradient, &|r| r.parameters[4] = 900);
        refused(&gradient, &|r| r.parameters[4] = 501);
        refused(&gradient, &|r| r.parameters[4] = -1);
        refused(&gradient, &|r| r.parameters[6] = 1001);
        refused(&gradient, &|r| r.parameters[1] = 900);
        refused(&gradient, &|r| r.parameters[3] = 4);
        refused(&gradient, &|r| {
            (r.parameters[3], r.parameters[6]) = (2, 800)
        });
        accepted(&gradient, &|r| r.parameters[4] = 500);
        let mut single = gradient.clone();
        assert!(single.remove_limit() && single.remove_limit());
        (single.parameters[4], single.colours[3].hue) = (600, 700);
        accepted(&single, &|r| {
            assert!(r.add_limit());
            assert_eq!(r.parameters[4..7], [300, 600, 600]);
        });
        refused(&single, &|r| {
            assert!(r.add_limit());
            r.parameters[6] = 700;
        });
        refused(&single, &|r| r.parameters[5..7].fill(600));
        refused(&single, &|r| {
            let last = r.colours[3];
            r.colours[4..].fill(last);
        });
        accepted(&gradient, &|r| r.parameters[4] = 0);

        let bar = Effect::BarGraph.defaults(0, 0, 15);
        refused(&bar, &|r| r.parameters[6] = 150);
        refused(&bar, &|r| r.parameters[4] = 101);
        refused(&bar, &|r| (r.parameters[3], r.parameters[6]) = (3, 150));
        refused(&bar, &|r| r.parameters[3] = 3);
        refused(&bar, &|r| r.colours[5].hue = 1);
        accepted(&bar, &|r| {
            (r.parameters[3], r.parameters[5], r.parameters[6]) = (3, 60, 100);
        });
        accepted(&bar, &|r| assert!(r.add_limit() && r.add_limit()));

        let breathing = Effect::Breathing.defaults(0, 0, 15);
        refused(&breathing, &|r| r.speed.to = 10001);
        refused(&breathing, &|r| r.speed.from = -10001);
        accepted(&breathing, &|r| {
            (r.speed.from, r.speed.to) = (-10000, 10000)
        });
        accepted(&breathing, &|r| r.speed.from = r.speed.to);
        // Its ends are 0 and 100, its outputs 1 and 100.
        let crossed = |r: &mut LedRecord, from, to| {
            (r.speed.from, r.speed.to) = (from, to);
            (r.speed.at_from, r.speed.at_to) = (100, 1);
        };
        refused(&breathing, &|r| r.speed.from = 150);
        accepted(&breathing, &|r| crossed(r, 100, 150));
        accepted(&breathing, &|r| crossed(r, -50, 0));
        accepted(&breathing, &|r| r.speed.to = 2500);
        for output in [0, 101] {
            refused(&breathing, &|r| r.speed.at_to = output);
        }
        let blinking = Effect::Blinking.defaults(0, 0, 15);
        refused(&blinking, &|r| r.colours[3].hue = 1);
        refused(&blinking, &|r| r.speed.to = 2500);
        let switch = Effect::ColourSwitch.defaults(0, 0, 15);
        refused(&switch, &|r| r.brightness.to = 70);
        refused(&switch, &|r| (r.source, r.brightness.to) = (0, 71));
        for (source, own) in [
            (0, (20, 70)),
            (4, (0, 300)),
            (0x15, (0, 2500)),
            (0x1C, (0, 100)),
        ] {
            for ends in [(20, 70), (0, 300), (0, 1000), (0, 2500), (0, 100)] {
                let choose = |r: &mut LedRecord| {
                    r.source = source;
                    (r.brightness.from, r.brightness.to) = ends;
                };
                // The ends it starts with may stay.
                if ends == own || ends == (switch.brightness.from, switch.brightness.to) {
                    accepted(&switch, &choose);
                } else {
                    refused(&switch, &choose);
                }
            }
        }
        accepted(&switch, &|r| r.speed.to = 71);
        accepted(&switch, &|r| {
            r.source = 0;
            (r.speed.from, r.speed.to) = (20, 70);
            (r.brightness.from, r.brightness.to) = (20, 70);
        });
    }

    #[test]
    fn an_effect_coldplate_does_not_edit_can_only_be_moved_replaced_or_removed() {
        for effect in [0x30, Effect::SoundBars.code(), Effect::Ambient.code()] {
            let old = LedRecord {
                effect,
                first_led: 3,
                led_count: 4,
                ..LedRecord::removed(0)
            };
            let before = holding(&old);
            let mut new = old.clone();
            new.first_led = 9;
            assert!(with_record(&before, led(1), &new).is_ok());
            new.flags ^= 1;
            assert!(with_record(&before, led(1), &new).is_err());
            assert!(with_record(&before, led(2), &old).is_err());
            let rainbow = Effect::RotatingRainbow.defaults(0, 3, 4);
            assert!(with_record(&before, led(1), &rainbow).is_ok());
            assert!(with_record(&before, led(1), &LedRecord::removed(0)).is_ok());
        }
    }

    #[test]
    fn a_record_is_replaced_only_where_it_is_still_the_one_that_was_read() {
        let texts = |settings: &Settings| hex::encode(&settings.led(led(1)).to_bytes());
        let audio = Effect::ALL
            .into_iter()
            .find(|effect| !editable(*effect))
            .unwrap();
        let first = holding(&audio.defaults(0, 0, 15));
        let next = Effect::Rain.defaults(0, 0, 15);
        let second = first.with_led(led(1), &next);
        let (old, new) = (texts(&first), texts(&second));
        let changed = replaced(&first, 1, [&old, &new], None).unwrap();
        assert_eq!(changed, second);
        let outside = |settings: &Settings| {
            let mut bytes = settings.as_report()[..SETTINGS_REPORT_LEN - 2].to_vec();
            bytes.drain(0x18D..0x18D + LED_RECORD_LEN);
            bytes
        };
        assert_eq!(outside(&changed), outside(&first));

        assert!(replaced(&second, 1, [&old, &new], None).is_err());
        assert!(replaced(&first, 2, [&old, &new], None).is_err());
        assert!(replaced(&first, 0, [&old, &new], None).is_err());
        assert!(replaced(&first, 9, [&old, &new], None).is_err());
        assert!(replaced(&first, 1, [&old, &new[2..]], None).is_err());
        assert!(replaced(&first, 1, [&old, "zz"], None).is_err());
        assert!(replaced(&first, 1, [&old, &old], Some(&first)).is_err());

        assert!(replaced(&second, 1, [&new, &old], None).is_err());
        let undone = replaced(&second, 1, [&new, &old], Some(&first)).unwrap();
        assert_eq!(
            undone, first,
            "the undo brings back a record nobody could choose"
        );
    }
}
