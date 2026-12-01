use coldplate_ipc::Finish;

const ICONS: [(&str, &str); 28] = [
    (
        "check-circle",
        "M12 2 a10 10 0 1 0 0 20 a10 10 0 1 0 0 -20 Z M12 4.2 a7.8 7.8 0 1 1 0 15.6 a7.8 7.8 0 1 1 0 -15.6 Z M7.2 12.3 l1.5 -1.5 l2.3 2.3 l4.8 -4.8 l1.5 1.5 l-6.3 6.3 Z",
    ),
    (
        "warning",
        "M12 2.5 L23 21.5 H1 Z M12 6.5 L4.5 19.5 H19.5 Z M11 10.5 h2 v5 h-2 Z M11 16.8 h2 v2 h-2 Z",
    ),
    (
        "fan",
        "M9.87 10.51 Q5.38 8.48 6.7 2.82 A10.6 10.6 0 0 1 15.97 2.17 Q16.75 8.01 14.13 10.51 Z M14.36 10.9 Q18.36 8.03 22.6 12 A10.6 10.6 0 0 1 18.53 20.35 Q13.08 18.11 12.23 14.59 Z M11.77 14.59 Q12.26 19.5 6.7 21.18 A10.6 10.6 0 0 1 1.5 13.48 Q6.17 9.88 9.64 10.9 Z M14 12 A2 2 0 1 0 10 12 A2 2 0 1 0 14 12 Z",
    ),
    (
        "bell",
        "M12 3 a6 6 0 0 0 -6 6 v5 l-2 3 h16 l-2 -3 V9 a6 6 0 0 0 -6 -6 Z M10 19 a2 2 0 0 0 4 0 Z",
    ),
    (
        "gauge",
        "M2 16 a10 10 0 0 1 20 0 h-3 a7 7 0 0 0 -14 0 Z M10.8 15.4 L17 7.5 L13.4 16.6 Z",
    ),
    (
        "pressure",
        "M12 3 a9 9 0 1 0 0 18 a9 9 0 1 0 0 -18 Z M12 5 a7 7 0 1 1 0 14 a7 7 0 1 1 0 -14 Z M11 12.6 L16 7 L13 13.6 Z M7 16 h10 v1.5 H7 Z",
    ),
    (
        "thermometer",
        "M10 4 a2 2 0 0 1 4 0 v9.3 a4.5 4.5 0 1 1 -4 0 Z M11.3 8 h1.4 v6.4 a2.6 2.6 0 1 1 -1.4 0 Z",
    ),
    (
        "drop",
        "M12 2.5 C12 2.5 5 10.5 5 15 a7 7 0 0 0 14 0 C19 10.5 12 2.5 12 2.5 Z",
    ),
    (
        "flow",
        "M2 6.5 h13 V3.5 l6 4.5 l-6 4.5 v-3 H2 Z M2 15 h8 v-3 l6 4.5 l-6 4.5 v-3 H2 Z",
    ),
    (
        "pump",
        "M11 4 a8 8 0 1 0 0 16 a8 8 0 1 0 0 -16 Z M11 6.2 a5.8 5.8 0 1 1 0 11.6 a5.8 5.8 0 1 1 0 -11.6 Z M11 9.5 a2.5 2.5 0 1 0 0 5 a2.5 2.5 0 1 0 0 -5 Z M17 3 h5 v4.5 h-3.2 Z",
    ),
    (
        "controller",
        "M6 6 h12 v12 H6 Z M9 9 v6 h6 V9 Z M8 2 h2 v3 H8 Z M14 2 h2 v3 h-2 Z M8 19 h2 v3 H8 Z M14 19 h2 v3 h-2 Z M2 8 h3 v2 H2 Z M2 14 h3 v2 H2 Z M19 8 h3 v2 h-3 Z M19 14 h3 v2 h-3 Z",
    ),
    (
        "switch-on",
        "M7 7 h10 a5 5 0 0 1 0 10 H7 a5 5 0 0 1 0 -10 Z M17 9 a3 3 0 1 0 0 6 a3 3 0 1 0 0 -6 Z",
    ),
    (
        "switch-off",
        "M7 7 h10 a5 5 0 0 1 0 10 H7 a5 5 0 0 1 0 -10 Z M7 8.5 a3.5 3.5 0 1 0 0 7 h10 a3.5 3.5 0 1 0 0 -7 Z M7 10 a2 2 0 1 0 0 4 a2 2 0 1 0 0 -4 Z",
    ),
    ("bolt", "M13 2 L4 14 h6 l-1 8 l9 -12 h-6 Z"),
    ("dot", "M12 7 a5 5 0 1 0 0 10 a5 5 0 1 0 0 -10 Z"),
    (
        "picture",
        "M3 5 h18 v14 H3 Z M5 7 v8.5 l4 -4 l3 3 l3.5 -4.5 L19 15 V7 Z M8.5 8 a1.6 1.6 0 1 0 0 3.2 a1.6 1.6 0 1 0 0 -3.2 Z",
    ),
    (
        "moon",
        "M20.86 13.61 A9 9 0 1 1 10.39 3.14 A7.5 7.5 0 0 0 20.86 13.61 Z",
    ),
    (
        "sun",
        "M12 7.5 a4.5 4.5 0 1 0 0 9 a4.5 4.5 0 1 0 0 -9 Z M11 2.7 h2 v3.5 h-2 Z M11 17.8 h2 v3.5 h-2 Z M2.7 11 h3.5 v2 h-3.5 Z M17.8 11 h3.5 v2 h-3.5 Z M15.39 16.81 L17.87 19.29 L19.29 17.87 L16.81 15.39 Z M8.61 16.81 L6.13 19.29 L4.71 17.87 L7.19 15.39 Z M15.39 7.19 L17.87 4.71 L19.29 6.13 L16.81 8.61 Z M8.61 7.19 L6.13 4.71 L4.71 6.13 L7.19 8.61 Z",
    ),
    (
        "flame",
        "M12 2 C13 6 18 8.5 18 14.5 a6 6 0 0 1 -12 0 C6 11.5 7.5 9.5 9 8.5 C9 10.5 10 12 11 12.5 C11 8.5 12.8 5.5 12 2 Z M12 13.5 C13.6 15 14.6 16 14.6 17.6 a2.6 2.6 0 0 1 -5.2 0 C9.4 16 10.4 15 12 13.5 Z",
    ),
    (
        "leaf",
        "M20.5 3.5 C11 3.5 4 7.5 4 14.5 c0 2 0.5 3.5 1.3 4.8 C7 12.5 10.5 9.5 15 7.5 C11 10.5 8.6 14 7.4 20.3 C8.6 20.8 9.8 21 11 21 C17 21 20.5 15 20.5 3.5 Z",
    ),
    (
        "power",
        "M17.16 4.63 A9 9 0 1 1 6.84 4.63 L7.98 6.27 A7 7 0 1 0 16.02 6.27 Z M11 2 h2 v10 h-2 Z",
    ),
    (
        "star",
        "M12 2.6 L14.47 9.2 L21.51 9.51 L15.99 13.9 L17.88 20.69 L12 16.8 L6.12 20.69 L8.01 13.9 L2.49 9.51 L9.53 9.2 Z",
    ),
    (
        "plus",
        "M10.5 4 h3 v6.5 h6.5 v3 h-6.5 v6.5 h-3 v-6.5 h-6.5 v-3 h6.5 Z",
    ),
    ("minus", "M4 10.5 h16 v3 h-16 Z"),
    (
        "reset",
        "M19.99 9.09 A8.5 8.5 0 1 1 12 3.5 L12 6 A6 6 0 1 0 17.64 9.95 Z M12 1.2 L16 4.75 L12 8.3 Z",
    ),
    (
        "slider",
        "M2 11 h2.8 v2 H2 Z M8 8.6 a3.4 3.4 0 1 0 0 6.8 a3.4 3.4 0 1 0 0 -6.8 Z M11.6 11 h10.4 v2 h-10.4 Z",
    ),
    (
        "gamepad",
        "M7 7 h10 a5 5 0 0 1 5 5 v2.5 a3.5 3.5 0 0 1 -6.3 2.1 L14.5 15 h-5 l-1.2 1.6 A3.5 3.5 0 0 1 2 14.5 V12 a5 5 0 0 1 5 -5 Z M6 9.5 h2 v1.5 h1.5 v2 H8 v1.5 H6 V13 H4.5 v-2 H6 Z M16 9.6 a1.1 1.1 0 1 0 0 2.2 a1.1 1.1 0 1 0 0 -2.2 Z M18.2 11.8 a1.1 1.1 0 1 0 0 2.2 a1.1 1.1 0 1 0 0 -2.2 Z",
    ),
    (
        "snowflake",
        "M12 10.2 a1.8 1.8 0 1 0 0 3.6 a1.8 1.8 0 1 0 0 -3.6 Z M13.00 9.40 L13.00 2.00 L11.00 2.00 L11.00 9.40 Z M14.75 11.57 L21.16 7.87 L20.16 6.13 L13.75 9.83 Z M13.75 14.17 L20.16 17.87 L21.16 16.13 L14.75 12.43 Z M11.00 14.60 L11.00 22.00 L13.00 22.00 L13.00 14.60 Z M9.25 12.43 L2.84 16.13 L3.84 17.87 L10.25 14.17 Z M10.25 9.83 L3.84 6.13 L2.84 7.87 L9.25 11.57 Z",
    ),
];

pub fn commands(name: &str) -> &'static str {
    ICONS
        .iter()
        .find(|(known, _)| *known == name)
        .or_else(|| ICONS.iter().find(|(known, _)| *known == "dot"))
        .map_or("", |(_, commands)| commands)
}

pub fn names() -> impl Iterator<Item = &'static str> {
    ICONS.iter().map(|(name, _)| *name)
}

macro_rules! art {
    ($finish:literal, $file:literal) => {
        concat!(
            "../../../assets/icons/flow-window/",
            $finish,
            "/hicolor/",
            $file
        )
    };
}

fn png(finish: Finish) -> &'static [u8] {
    match finish {
        Finish::Copper => include_bytes!(art!(
            "copper",
            "64x64/apps/io.github.sknowledge1.Coldplate.png"
        )),
        Finish::Black => include_bytes!(art!(
            "black",
            "64x64/apps/io.github.sknowledge1.Coldplate.png"
        )),
        Finish::White => include_bytes!(art!(
            "white",
            "64x64/apps/io.github.sknowledge1.Coldplate.png"
        )),
    }
}

pub fn pixels(finish: Finish) -> Option<(u32, u32, Vec<u8>)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(png(finish)));
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    pixels.truncate(info.buffer_size());
    Some((info.width, info.height, pixels))
}
