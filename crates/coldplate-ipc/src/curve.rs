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
    counted(from, step, low, high, shape)
}

fn counted(from: i32, step: i32, low: i32, high: i32, shape: i32) -> ([(i32, i32); POINTS], i32) {
    let parts = |value: i32| f64::from(value) / 100.0;
    let cut = |value: f64| (value * 100.0) as i32;
    let at = |index: usize| parts(from) + index as f64 * parts(step);
    let points = std::array::from_fn(|index| {
        let share = along(index, shape) * 100.0 * (parts(high - low) / 100.0);
        let power = parts(low) + share;
        // A cut fraction must not turn 1 % into 0 %, which stops a fan.
        let power = if power < 1.0 - 1e-6 {
            0
        } else {
            cut(power).clamp(100, 10_000)
        };
        (cut(at(index)), power)
    });
    (points, cut((at(1) + at(2)) / 2.0))
}

fn along(index: usize, shape: i32) -> f64 {
    let shape = shape.clamp(*SHAPES.start(), *SHAPES.end());
    let exponent = 1.0 + 0.07 * f64::from(shape.abs());
    let x = index as f64 / (POINTS - 1) as f64;
    if shape >= 0 {
        x.powf(exponent)
    } else {
        1.0 - (1.0 - x).powf(exponent)
    }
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
    let mut points = [(0, 0); POINTS];
    for (index, point) in points.iter_mut().enumerate() {
        let along = along(index, shape);
        let power = f64::from(low) + f64::from(high - low) * along;
        let power = (power + 1e-6).floor().clamp(0.0, 10_000.0) as i32;
        let power = if power < 100 { 0 } else { power };
        *point = (from + index as i32 * step, power);
    }
    (points, from + step * 3 / 2)
}

fn check(from: i32, to: i32, low: i32, high: i32, shape: i32) -> Result<(), String> {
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
    Ok(())
}

pub fn made(
    from: i32,
    to: i32,
    low: i32,
    high: i32,
    shape: i32,
) -> Result<([(i32, i32); POINTS], i32), String> {
    check(from, to, low, high, shape)?;
    Ok(spaced(from, step_below_highest(from, to), low, high, shape))
}

pub fn made_to_the_hundredth(
    from: i32,
    to: i32,
    low: i32,
    high: i32,
    shape: i32,
) -> Result<([(i32, i32); POINTS], i32), String> {
    check(from, to, low, high, shape)?;
    Ok(counted(
        from,
        step_below_highest(from, to),
        low,
        high,
        shape,
    ))
}

pub fn made_shape(curve: &[(i32, i32)]) -> Option<i32> {
    let (first, last) = (curve.first()?, curve.last()?);
    let last_index = (POINTS - 1) as i32;
    let step = (last.0 - first.0) / last_index;
    let whole_step = (last.0 - first.0 + last_index / 2) / last_index;
    let mut shapes: Vec<i32> = SHAPES.collect();
    shapes.sort_by_key(|shape| shape.abs());
    shapes.into_iter().find(|&shape| {
        spaced(first.0, step, first.1, last.1, shape).0 == curve
            || (first.0 - 1..=first.0 + 1).any(|from| {
                (last.1..=last.1 + 1)
                    .any(|high| counted(from, whole_step, first.1, high, shape).0 == curve)
            })
    })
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
                2700, 2790, 2880, 2970, 3060, 3150, 3240, 3329, 3420, 3510, 3600, 3690, 3779, 3870,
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

    fn shape(curve: &[(i32, i32)]) -> i32 {
        made_shape(curve).unwrap_or(0)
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
    fn ten_automatic_curves_match_the_recorded_ones_to_the_hundredth() {
        let recorded = [
            (
                (2050, 4500, 0, 10000, 0),
                2290,
                [
                    2050, 2210, 2370, 2530, 2690, 2850, 3010, 3170, 3329, 3490, 3650, 3810, 3970,
                    4130, 4290, 4450,
                ],
                [
                    0, 666, 1333, 2000, 2666, 3333, 4000, 4666, 5333, 6000, 6666, 7333, 8000, 8666,
                    9333, 10000,
                ],
            ),
            (
                (2050, 4030, 0, 10000, 0),
                2245,
                [
                    2050, 2180, 2310, 2440, 2570, 2700, 2830, 2960, 3090, 3220, 3350, 3479, 3610,
                    3740, 3870, 4000,
                ],
                [
                    0, 666, 1333, 2000, 2666, 3333, 4000, 4666, 5333, 6000, 6666, 7333, 8000, 8666,
                    9333, 10000,
                ],
            ),
            (
                (2050, 4030, 2100, 10000, 0),
                2245,
                [
                    2050, 2180, 2310, 2440, 2570, 2700, 2830, 2960, 3090, 3220, 3350, 3479, 3610,
                    3740, 3870, 4000,
                ],
                [
                    2100, 2626, 3153, 3679, 4206, 4733, 5260, 5786, 6313, 6840, 7366, 7893, 8420,
                    8946, 9473, 10000,
                ],
            ),
            (
                (2050, 4030, 2100, 9000, 0),
                2245,
                [
                    2050, 2180, 2310, 2440, 2570, 2700, 2830, 2960, 3090, 3220, 3350, 3479, 3610,
                    3740, 3870, 4000,
                ],
                [
                    2100, 2560, 3020, 3479, 3940, 4400, 4859, 5320, 5780, 6240, 6700, 7159, 7619,
                    8080, 8540, 9000,
                ],
            ),
            (
                (2050, 4030, 2100, 9000, 15),
                2245,
                [
                    2050, 2180, 2310, 2440, 2570, 2700, 2830, 2960, 3090, 3220, 3350, 3479, 3610,
                    3740, 3870, 4000,
                ],
                [
                    2100, 2126, 2210, 2354, 2559, 2825, 3154, 3546, 4001, 4521, 5105, 5753, 6467,
                    7245, 8089, 9000,
                ],
            ),
            (
                (2050, 4030, 2100, 9000, 16),
                2245,
                [
                    2050, 2180, 2310, 2440, 2570, 2700, 2830, 2960, 3090, 3220, 3350, 3479, 3610,
                    3740, 3870, 4000,
                ],
                [
                    2100, 2122, 2196, 2327, 2518, 2771, 3089, 3471, 3920, 4436, 5021, 5675, 6399,
                    7194, 8061, 9000,
                ],
            ),
            (
                (2050, 4030, 2100, 9000, 30),
                2245,
                [
                    2050, 2180, 2310, 2440, 2570, 2700, 2830, 2960, 3090, 3220, 3350, 3479, 3610,
                    3740, 3870, 4000,
                ],
                [
                    2100, 2101, 2113, 2146, 2214, 2328, 2502, 2749, 3082, 3516, 4063, 4738, 5554,
                    6527, 7671, 9000,
                ],
            ),
            (
                (2050, 4030, 2100, 9000, -30),
                2245,
                [
                    2050, 2180, 2310, 2440, 2570, 2700, 2830, 2960, 3090, 3220, 3350, 3479, 3610,
                    3740, 3870, 4000,
                ],
                [
                    2100, 3428, 4572, 5545, 6361, 7036, 7583, 8017, 8350, 8597, 8771, 8885, 8953,
                    8986, 8998, 9000,
                ],
            ),
            (
                (2000, 4030, 2100, 9000, -30),
                2210,
                [
                    2000, 2140, 2280, 2420, 2560, 2700, 2840, 2979, 3120, 3260, 3400, 3540, 3679,
                    3820, 3959, 4100,
                ],
                [
                    2100, 3428, 4572, 5545, 6361, 7036, 7583, 8017, 8350, 8597, 8771, 8885, 8953,
                    8986, 8998, 9000,
                ],
            ),
            (
                (2000, 4500, 2100, 9000, -30),
                2254,
                [
                    2000, 2170, 2340, 2510, 2680, 2850, 3020, 3190, 3360, 3529, 3700, 3870, 4040,
                    4209, 4380, 4550,
                ],
                [
                    2100, 3428, 4572, 5545, 6361, 7036, 7583, 8017, 8350, 8597, 8771, 8885, 8953,
                    8986, 8998, 9000,
                ],
            ),
        ];
        for ((from, to, low, high, made), start, degrees, percents) in recorded {
            let (curve, startup) = automatic(from, to, low, high, made);
            let case = format!("{from} {to} {low} {high} {made}");
            assert_eq!(temperatures(&curve), degrees, "{case}");
            assert_eq!(powers(&curve), percents, "{case}");
            assert_eq!(startup, start, "{case}");
        }
    }

    #[test]
    fn a_checked_curve_differs_from_the_automatic_one_only_to_stay_within_the_highest() {
        let (curve, _) = made_to_the_hundredth(2500, 4500, 2000, 10_000, 0).unwrap();
        assert_eq!(
            temperatures(&curve),
            [
                2500, 2630, 2760, 2890, 3020, 3150, 3279, 3410, 3540, 3670, 3800, 3929, 4060, 4190,
                4320, 4450
            ]
        );
        let (_, startup) = made_to_the_hundredth(2000, 4500, 2000, 10_000, 0).unwrap();
        assert_eq!(startup, 2254);
        for from in (LOWEST..=HIGHEST - 100).step_by(70) {
            for to in (from + 100..=HIGHEST).step_by(130) {
                let made = made_to_the_hundredth(from, to, 2100, 9000, 12).unwrap();
                let automatic = automatic(from, to, 2100, 9000, 12);
                if automatic.0[POINTS - 1].0 <= HIGHEST {
                    assert_eq!(made, automatic, "{from} {to}");
                }
                assert!(made.0[POINTS - 1].0 <= HIGHEST, "{from} {to}");
                assert_eq!(shape(&made.0), 12, "{from} {to}");
            }
        }
        assert!(made_to_the_hundredth(2500, 2599, 0, 10_000, 0).is_err());
    }

    #[test]
    fn a_point_on_one_percent_keeps_its_power_only_to_the_hundredth() {
        let power = |(curve, _): ([(i32, i32); POINTS], i32)| curve[1].1;
        assert_eq!(power(made(2500, 4500, 13, 7200, 9).unwrap()), 0);
        assert_eq!(
            power(made_to_the_hundredth(2500, 4500, 13, 7200, 9).unwrap()),
            100
        );
        for low in (0..=2000).step_by(13) {
            for shape in SHAPES {
                let (before, _) = made(2500, 4500, low, 7200, shape).unwrap();
                let (now, _) = made_to_the_hundredth(2500, 4500, low, 7200, shape).unwrap();
                for (before, now) in before.iter().zip(&now) {
                    let near = before.1.abs_diff(now.1) <= 1 || (before.1, now.1) == (0, 100);
                    assert!(near, "{low} {shape}: {before:?} {now:?}");
                }
            }
        }
    }

    #[test]
    fn a_curve_from_below_zero_tells_its_shape() {
        for from in (LOWEST..0).step_by(10) {
            for shape in SHAPES {
                let (curve, _) = automatic(from, from + 3000, 2000, 10_000, shape);
                assert_eq!(super::made_shape(&curve), Some(shape), "{from} {shape}");
            }
        }
    }

    #[test]
    fn curves_made_before_and_after_the_exact_rounding_tell_their_shape() {
        for from in (2000..=4000).step_by(130) {
            for (low, high) in [(0, 10_000), (2100, 9000), (1700, 8300), (3000, 7100)] {
                for made in SHAPES {
                    let step = step(from, from + 1970);
                    for curve in [
                        spaced(from, step, low, high, made).0,
                        counted(from, step, low, high, made).0,
                    ] {
                        assert_eq!(shape(&curve), made, "{from} {low} {high}");
                    }
                }
            }
        }
    }

    #[test]
    fn one_percent_stays_one_percent_and_less_becomes_zero() {
        assert_eq!(automatic(1000, 3000, 2900, 100, 0).0[15].1, 100);
        assert_eq!(automatic(1000, 3000, 0, 300, 0).0[5].1, 100);
        for low in (0..=10_000).step_by(100) {
            for high in (0..=10_000).step_by(100) {
                for made in [-30, -7, 0, 7, 30] {
                    let (now, _) = automatic(1000, 3000, low, high, made);
                    let (before, _) = spaced(1000, step(1000, 3000), low, high, made);
                    for (now, before) in now.iter().zip(before) {
                        assert_eq!(now.1 == 0, before.1 == 0, "{low} {high} {made}");
                        assert!((before.1 - 1..=before.1).contains(&now.1));
                    }
                }
            }
        }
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
        for (point, temperature) in temperatures(&curve).into_iter().enumerate() {
            let even = 4000 + 10 * point as i32;
            assert!((even - 1..=even).contains(&temperature), "{temperature}");
        }
        assert!((4014..=4015).contains(&startup));
        let (apart, _) = automatic(4000, 4050, 0, 10_000, 0);
        assert!(apart.iter().all(|point| point.0 == 4000));
        let (highest, _) = automatic(HIGHEST, HIGHEST, 0, 10_000, 0);
        assert!(highest.iter().all(|point| point.0 == HIGHEST));
    }
}
