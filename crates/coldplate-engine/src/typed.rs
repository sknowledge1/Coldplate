const PLACES: i32 = 9;

pub fn typed_number(
    text: &str,
    scale: i32,
    decimals: i32,
    minimum: i32,
    maximum: i32,
    refuse: bool,
) -> Option<i32> {
    let text = text.trim().replace(',', ".");
    let number: f64 = text
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())?;
    let scale = i128::from(scale.max(1));
    let decimals = decimals.clamp(0, PLACES) as u32;
    let exact = number * scale as f64;
    let slack = 1e-9 * exact.abs().max(1.0);
    if refuse && (exact < f64::from(minimum) - slack || exact > f64::from(maximum) + slack) {
        return None;
    }
    let typed = round_half_away(&format!("{number}"), PLACES as u32)?;
    let unit = 10_i128.pow(decimals);
    let all = 10_i128.pow(PLACES as u32);
    let raw = if unit > scale {
        divide_half_away(typed.checked_mul(scale)?, all)
    } else {
        divide_half_away(
            divide_half_away(typed, all / unit).checked_mul(scale)?,
            unit,
        )
    };
    let raw = raw.clamp(i128::from(minimum), i128::from(maximum.max(minimum)));
    i32::try_from(raw).ok()
}

fn round_half_away(text: &str, decimals: u32) -> Option<i128> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if !whole
        .bytes()
        .chain(fraction.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let kept = decimals as usize;
    let mut count: i128 = 0;
    for digit in whole
        .bytes()
        .chain(fraction.bytes().chain(std::iter::repeat(b'0')).take(kept))
    {
        count = count
            .checked_mul(10)?
            .checked_add(i128::from(digit - b'0'))?;
    }
    if fraction
        .as_bytes()
        .get(kept)
        .is_some_and(|&digit| digit >= b'5')
    {
        count += 1;
    }
    Some(if negative { -count } else { count })
}

fn divide_half_away(value: i128, by: i128) -> i128 {
    let half = by / 2;
    if by % 2 == 0 && value.rem_euclid(by) == half {
        return value / by + value.signum();
    }
    if value >= 0 {
        (value + half) / by
    } else {
        (value - half) / by
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn takes(
        (scale, decimals, minimum, maximum): (i32, i32, i32, i32),
        cases: &[(&str, Option<i32>)],
    ) {
        for &(text, expected) in cases {
            assert_eq!(
                typed_number(text, scale, decimals, minimum, maximum, true),
                expected,
                "{text} in a field of scale {scale} with {decimals} decimals"
            );
        }
    }

    #[test]
    fn a_curve_point_is_a_tenth_of_a_degree_and_of_a_percent() {
        let temperature = (100, 1, -2000, 11_000);
        takes(
            temperature,
            &[
                ("7.25", Some(730)),
                ("20", Some(2000)),
                ("-10", Some(-1000)),
                ("-10.1", Some(-1010)),
                ("-20", Some(-2000)),
                ("110", Some(11_000)),
                ("110.1", None),
                ("111", None),
                ("-20.1", None),
                ("-50", None),
            ],
        );
        let power = (100, 1, 0, 10_000);
        takes(
            power,
            &[
                ("12.345", Some(1230)),
                ("12.35", Some(1240)),
                ("101", None),
                ("-1", None),
            ],
        );
        takes(temperature, &[("33.35", Some(3340)), ("33.25", Some(3330))]);
    }

    #[test]
    fn the_target_temperature_mode_takes_its_measured_ranges() {
        takes(
            (100, 1, -4000, 12_000),
            &[
                ("35.25", Some(3530)),
                ("-40", Some(-4000)),
                ("120", Some(12_000)),
                ("120.1", None),
                ("125", None),
                ("-40.1", None),
                ("-50", None),
            ],
        );
        takes(
            (1, 0, 0, 30_000),
            &[
                ("1.5", Some(2)),
                ("2.5", Some(3)),
                ("30000", Some(30_000)),
                ("30001", None),
            ],
        );
        takes(
            (10, 1, 1, 600),
            &[
                ("0.15", Some(2)),
                ("0.1", Some(1)),
                ("60", Some(600)),
                ("0", None),
                ("0.05", None),
                ("60.1", None),
                ("75", None),
            ],
        );
        takes(
            (100, 1, 0, 1000),
            &[("0.05", Some(10)), ("0.15", Some(20)), ("10.1", None)],
        );
    }

    #[test]
    fn two_decimals_round_a_half_away_from_zero() {
        takes(
            (100, 2, -1500, 1500),
            &[
                ("1.234", Some(123)),
                ("1.005", Some(101)),
                ("-1.005", Some(-101)),
                ("15", Some(1500)),
                ("-15", Some(-1500)),
                ("15.01", None),
                ("-15.01", None),
            ],
        );
    }
}
