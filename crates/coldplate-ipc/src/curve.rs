use crate::i18n::tr;

pub const POINTS: usize = 16;

pub const LOWEST: i32 = -2000;
pub const HIGHEST: i32 = 11_000;

pub const SHAPES: std::ops::RangeInclusive<i32> = -30..=30;

pub fn automatic(
    from: i32,
    to: i32,
    low: i32,
    high: i32,
    shape: i32,
) -> ([(i32, i32); POINTS], i32) {
    let step = if from == to {
        ((HIGHEST - from) / (POINTS - 1) as i32).clamp(0, 10)
    } else {
        step(from, to)
    };
    spaced(from, step, low, high, shape)
}

fn step(from: i32, to: i32) -> i32 {
    let last = (POINTS - 1) as i32;
    let span = (to - from).max(0) / 10;
    ((span + last / 2) / last) * 10
}

fn step_below_highest(from: i32, to: i32) -> i32 {
    step(from, to).min((HIGHEST - from) / (POINTS - 1) as i32)
}

fn spaced(from: i32, step: i32, low: i32, high: i32, shape: i32) -> ([(i32, i32); POINTS], i32) {
    let last = (POINTS - 1) as i32;
    let shape = shape.clamp(*SHAPES.start(), *SHAPES.end());
    let exponent = 1.0 + 0.07 * f64::from(shape.abs());
    let mut points = [(0, 0); POINTS];
    for (index, point) in points.iter_mut().enumerate() {
        let x = index as f64 / f64::from(last);
        let along = if shape >= 0 {
            x.powf(exponent)
        } else {
            1.0 - (1.0 - x).powf(exponent)
        };
        let power = f64::from(low) + f64::from(high - low) * along;
        let power = (power + 1e-6).floor().clamp(0.0, 10_000.0) as i32;
        let power = if power < 100 { 0 } else { power };
        *point = (from + index as i32 * step, power);
    }
    (points, from + step * 3 / 2)
}

pub fn made(
    from: i32,
    to: i32,
    low: i32,
    high: i32,
    shape: i32,
) -> Result<([(i32, i32); POINTS], i32), String> {
    let temperatures = LOWEST..=HIGHEST;
    if !temperatures.contains(&from) || !temperatures.contains(&to) {
        return Err(tr("Choose curve temperatures from −20 to 110 °C."));
    }
    if to - from < 100 {
        return Err(tr(
            "Make the highest curve temperature at least 1 K above the lowest.",
        ));
    }
    if !(0..=10_000).contains(&low) || !(0..=10_000).contains(&high) {
        return Err(tr("Choose curve powers from 0 to 100 %."));
    }
    if !SHAPES.contains(&shape) {
        return Err(tr("Choose a curve shape from −30 to 30."));
    }
    Ok(spaced(from, step_below_highest(from, to), low, high, shape))
}

pub fn shape(curve: &[(i32, i32)]) -> i32 {
    let (Some(first), Some(last)) = (curve.first(), curve.last()) else {
        return 0;
    };
    let step = (last.0 - first.0) / (POINTS - 1) as i32;
    let mut shapes: Vec<i32> = SHAPES.collect();
    shapes.sort_by_key(|shape| shape.abs());
    shapes
        .into_iter()
        .find(|&shape| spaced(first.0, step, first.1, last.1, shape).0 == curve)
        .unwrap_or(0)
}

pub fn with_point(curve: &[(i32, i32)], index: usize, point: (i32, i32)) -> Vec<(i32, i32)> {
    with_point_at(curve, index, point).0
}

pub fn with_point_at(
    curve: &[(i32, i32)],
    index: usize,
    point: (i32, i32),
) -> (Vec<(i32, i32)>, usize) {
    let mut marked: Vec<((i32, i32), bool)> = curve
        .iter()
        .enumerate()
        .map(|(place, &was)| {
            if place == index {
                (point, true)
            } else {
                (was, false)
            }
        })
        .collect();
    marked.sort_by_key(|&((temperature, _), _)| temperature);
    let at = marked.iter().position(|&(_, given)| given).unwrap_or(index);
    (marked.into_iter().map(|(point, _)| point).collect(), at)
}

pub fn place_after(held: usize, from: usize, to: usize) -> usize {
    if held == from {
        to
    } else if from < held && held <= to {
        held - 1
    } else if to <= held && held < from {
        held + 1
    } else {
        held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_point_is_found_again_after_another_one_moved_past_it() {
        let curve = [(1000, 1), (2000, 2), (3000, 3), (4000, 4)];
        for from in 0..curve.len() {
            for temperature in [500, 1500, 2500, 3500, 4500] {
                let (after, to) = with_point_at(&curve, from, (temperature, curve[from].1));
                for (held, point) in curve.iter().enumerate() {
                    assert_eq!(after[place_after(held, from, to)].1, point.1);
                }
            }
        }
    }

    fn powers(curve: &[(i32, i32); POINTS]) -> Vec<i32> {
        curve.iter().map(|point| point.1).collect()
    }

    fn temperatures(curve: &[(i32, i32); POINTS]) -> Vec<i32> {
        curve.iter().map(|point| point.0).collect()
    }

    #[test]
    fn the_step_is_a_fifteenth_of_the_span_rounded_to_a_tenth() {
        let (curve, startup) = automatic(2700, 4000, 1000, 10_000, 0);
        assert_eq!(
            temperatures(&curve),
            [
                2700, 2790, 2880, 2970, 3060, 3150, 3240, 3330, 3420, 3510, 3600, 3690, 3780, 3870,
                3960, 4050
            ],
            "the last point lies past the highest temperature"
        );
        assert_eq!(startup, 2835);
        assert_eq!(
            powers(&curve),
            [
                1000, 1600, 2200, 2800, 3400, 4000, 4600, 5200, 5800, 6400, 7000, 7600, 8200, 8800,
                9400, 10_000
            ]
        );
    }

    #[test]
    fn a_made_curve_tells_its_shape_and_an_edited_one_is_straight() {
        for made in SHAPES {
            let (mut curve, _) = automatic(2700, 4000, 2000, 10_000, made);
            assert_eq!(shape(&curve), made);
            curve[7].1 += 300;
            assert_eq!(shape(&curve), 0);
        }
        assert_eq!(shape(&automatic(2700, 4000, 5000, 5000, 20).0), 0);
        assert_eq!(shape(&[]), 0);
        assert_eq!(
            shape(&super::made(2500, HIGHEST, 2000, 10_000, 20).unwrap().0),
            20
        );
        assert_eq!(shape(&automatic(4000, 4000, 2000, 10_000, 20).0), 20);
        assert_eq!(shape(&automatic(4000, 4050, 2000, 10_000, 20).0), 20);
    }

    #[test]
    fn shapes_above_zero_rise_late_and_powers_below_one_percent_are_zero() {
        let (curve, _) = automatic(2000, 5000, 0, 10_000, 24);
        assert_eq!(
            powers(&curve),
            [
                0, 0, 0, 133, 289, 526, 858, 1296, 1855, 2543, 3373, 4355, 5498, 6814, 8311, 10_000
            ]
        );
    }

    #[test]
    fn the_highest_maximum_works_with_every_minimum() {
        for from in LOWEST..=HIGHEST - 100 {
            let (curve, _) = made(from, HIGHEST, 0, 10_000, 0).unwrap();
            assert!(curve.windows(2).all(|pair| pair[0].0 < pair[1].0), "{from}");
            assert!(
                (HIGHEST - 80..=HIGHEST).contains(&curve[POINTS - 1].0),
                "{from}"
            );
        }
    }

    #[test]
    fn a_curve_whose_ends_meet_keeps_a_tenth_of_a_degree_between_its_points() {
        let (curve, startup) = automatic(4000, 4000, 0, 10_000, 0);
        let expected: Vec<i32> = (0..16).map(|point| 4000 + 10 * point).collect();
        assert_eq!(temperatures(&curve), expected);
        assert_eq!(startup, 4015);
        let (apart, _) = automatic(4000, 4050, 0, 10_000, 0);
        assert!(apart.iter().all(|point| point.0 == 4000));
        let (highest, _) = automatic(HIGHEST, HIGHEST, 0, 10_000, 0);
        assert!(highest.iter().all(|point| point.0 == HIGHEST));
    }
}
