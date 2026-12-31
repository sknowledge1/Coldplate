//! Which changes of a whole LED record a QUADRO gets.
//! Every bit, word and range here was recorded on a virtual QUADRO, firmware 1034.

use coldplate_proto::octo::{
    CURVE_LIMIT, Curve, Effect, FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE, HUE_STEPS,
    LED_SOURCE_NONE, LedRecord, STRIP_LEDS,
};
use coldplate_proto::quadro::{LedController, Settings, SingleColour};

use crate::i18n::{tr, trf};
use crate::rgbpx::{self, Control, REVERSE, REVERSE_ROTATION};

/// Temperatures 1 to 4, flow, software sensors 1 to 16, then speed and output of fans 1 to 4.
/// The next code is sound.
pub const SOURCES: std::ops::RangeInclusive<i32> = 0..=0x1C;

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
    }
    controls
}

/// The switches that appear with a data source.
pub fn source_flags(effect: Effect) -> i32 {
    match effect {
        _ if !editable(effect) => 0,
        Effect::ColourSwitch => FLAG_SPEED_BY_SOURCE,
        Effect::Flame => FLAG_BRIGHTNESS_BY_SOURCE,
        _ => FLAG_SPEED_BY_SOURCE | FLAG_BRIGHTNESS_BY_SOURCE,
    }
}

fn on_strip(record: &LedRecord) -> bool {
    record.strip == 0
        && record.led_count > 0
        && i32::from(record.first_led) + i32::from(record.led_count) <= STRIP_LEDS
}

fn curve_allowed(from: Curve, to: Curve) -> bool {
    let end = |old: i16, new: i16| old == new || i32::from(new).abs() <= CURVE_LIMIT;
    (from.at_from, from.at_to) == (to.at_from, to.at_to)
        && end(from.from, to.from)
        && end(from.to, to.to)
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
    for control in controls(effect) {
        match control {
            Control::Slider(index, _, low, high) => word(index, low, high),
            Control::Switch(mask, _) => flags |= mask,
            Control::Colour(index, _) => colours |= 1 << index,
            Control::Colours => {
                let Some(list) = effect.colour_list() else {
                    continue;
                };
                let most = new.colours.len() - list.first;
                word(list.count, 1, most as i32);
                (list.first..new.colours.len()).for_each(|index| colours |= 1 << index);
            }
            Control::Limits => {
                let Some(limits) = effect.limits() else {
                    continue;
                };
                word(limits.count, 1, limits.most as i32);
                let (low, high) = (
                    new.parameters[limits.minimum],
                    new.parameters[limits.maximum],
                );
                let slots = old.parameters.iter().enumerate();
                for (index, limit) in slots.skip(limits.first).take(limits.most) {
                    // A bar graph starts with a third limit of 200 that is not in use yet.
                    let spare = i32::from(*limit).max(i32::from(high));
                    word(index, low.into(), spare);
                }
                (limits.first_colour..new.colours.len()).for_each(|index| colours |= 1 << index);
            }
        }
    }
    in_range
        && i32::from(old.flags ^ new.flags) & !flags == 0
        && (old.source == new.source
            || SOURCES.contains(&i32::from(new.source))
            || i32::from(new.source) == LED_SOURCE_NONE)
        && (old.rising, old.falling) == (new.rising, new.falling)
        && curve_allowed(old.speed, new.speed)
        && curve_allowed(old.brightness, new.brightness)
        && (0..new.parameters.len())
            .all(|n| words & 1 << n != 0 || old.parameters[n] == new.parameters[n])
        && (0..new.colours.len()).all(|n| {
            old.colours[n] == new.colours[n]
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
    let allowed = moved
        || new
            .known_effect()
            .filter(|effect| editable(*effect))
            .is_some_and(|effect| {
                let start = effect.defaults(0, new.first_led, new.led_count);
                (old.effect == new.effect && old.strip == 0 && edited(effect, &old, new))
                    || edited(effect, &start, new)
                    || (!old.present()
                        && LedController::all().any(|other| place(&before.led(other)) == *new))
            });
    if !allowed {
        return Err(tr("This RGBpx effect or source cannot be edited."));
    }
    Ok(before.with_led(led, new))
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
        assert_eq!(with_record(&after, led(1), &old).unwrap(), before);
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
        refused(&|r| r.rising = 11);
        refused(&|r| r.speed.at_to = 99);
        refused(&|r| r.colours[1].hue = 1536);
        refused(&|r| r.colours[5].hue = 1);
        refused(&|r| r.effect = 0x30);
        for effect in Effect::ALL.into_iter().filter(|effect| !editable(*effect)) {
            refused(&|r| *r = effect.defaults(0, 0, 15));
        }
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
}
