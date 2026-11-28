use std::f32::consts::TAU;

const RATE: u32 = 44_100;

pub const NAMES: [&str; 13] = [
    "",
    "default",
    "beep",
    "exclamation",
    "question",
    "asterisk",
    "information",
    "success",
    "warning",
    "alarm",
    "notification-1",
    "notification-2",
    "notification-3",
];

pub fn current(name: &str) -> &str {
    match name {
        "notification" => "notification-1",
        "info" => "information",
        other => other,
    }
}

pub fn event(name: &str) -> Option<&'static str> {
    Some(match current(name) {
        "beep" => "bell",
        "exclamation" => "dialog-warning",
        "question" => "dialog-question",
        "asterisk" | "information" => "dialog-information",
        _ => return None,
    })
}

fn tones(name: &str) -> Option<&'static [(f32, f32)]> {
    Some(match current(name) {
        "default" | "notification-1" => &[(2870.0, 0.2), (0.0, 0.04), (2150.0, 0.18)],
        "notification-2" => &[
            (3120.0, 0.2),
            (0.0, 0.05),
            (2340.0, 0.2),
            (0.0, 0.05),
            (3120.0, 0.3),
            (0.0, 0.05),
            (2340.0, 0.3),
        ],
        "notification-3" => &[(1530.0, 0.2), (0.0, 0.04), (1150.0, 0.1)],
        "success" => &[
            (3820.0, 0.22),
            (0.0, 0.04),
            (3030.0, 0.22),
            (0.0, 0.04),
            (3820.0, 0.52),
        ],
        "warning" => &[
            (1780.0, 0.2),
            (0.0, 0.1),
            (1780.0, 0.2),
            (0.0, 0.1),
            (1780.0, 0.33),
        ],
        "alarm" => &[
            (1740.0, 0.2),
            (1310.0, 0.2),
            (1740.0, 0.2),
            (1310.0, 0.2),
            (1740.0, 0.2),
            (1310.0, 0.2),
            (1740.0, 0.2),
            (1310.0, 0.2),
            (1740.0, 0.2),
            (1310.0, 0.2),
            (1740.0, 0.2),
            (1310.0, 0.2),
            (1740.0, 0.22),
        ],
        "beep" => &[(880.0, 0.2)],
        "exclamation" => &[(660.0, 0.2), (0.0, 0.05), (660.0, 0.2)],
        "question" => &[(523.3, 0.2), (659.3, 0.2)],
        "asterisk" | "information" => &[(659.3, 0.22)],
        _ => return None,
    })
}

pub fn wav(name: &str) -> Option<Vec<u8>> {
    let tones = tones(name)?;
    let mut samples: Vec<i16> = Vec::new();
    for &(frequency, seconds) in tones {
        let count = (seconds * RATE as f32).round() as usize;
        for index in 0..count {
            let time = index as f32 / RATE as f32;
            let edge = (index.min(count - 1 - index) as f32 / (0.008 * RATE as f32)).min(1.0);
            let level = if frequency > 0.0 {
                (time * frequency * TAU).sin() * 0.35 * edge
            } else {
                0.0
            };
            samples.push((level * f32::from(i16::MAX)) as i16);
        }
    }
    let data_bytes = (samples.len() * 2) as u32;
    let mut file = Vec::with_capacity(44 + samples.len() * 2);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&RATE.to_le_bytes());
    file.extend_from_slice(&(RATE * 2).to_le_bytes());
    file.extend_from_slice(&2u16.to_le_bytes());
    file.extend_from_slice(&16u16.to_le_bytes());
    file.extend_from_slice(b"data");
    file.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in samples {
        file.extend_from_slice(&sample.to_le_bytes());
    }
    Some(file)
}
