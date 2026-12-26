use super::*;

const LAYOUTS: [Layout; 6] = [
    layout(4, [2, 1, 0]),
    layout(4, [0, 1, 2]),
    layout(4, [1, 2, 3]),
    layout(4, [3, 2, 1]),
    layout(3, [0, 1, 2]),
    layout(3, [2, 1, 0]),
];

const fn layout(bytes: usize, [red, green, blue]: [usize; 3]) -> Layout {
    Layout {
        bytes,
        red,
        green,
        blue,
    }
}

pub(super) fn noise(length: usize, mut seed: u32) -> Vec<u8> {
    std::iter::repeat_with(|| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 11) as u8
    })
    .take(length)
    .collect()
}

pub(super) fn pixel_by_pixel(
    (width, height): (usize, usize),
    colour: impl Fn(usize, usize) -> [u8; 3],
) -> Picture {
    let (columns, rows) = (width / 8, height / 8);
    let mut blocks = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            let mut sums = [0u32; 3];
            for y in row * 8..row * 8 + 8 {
                for x in column * 8..column * 8 + 8 {
                    for (sum, value) in sums.iter_mut().zip(colour(x, y)) {
                        *sum += u32::from(value);
                    }
                }
            }
            blocks.push(sums.map(|sum| (sum / 64) as u8));
        }
    }
    Picture {
        columns,
        rows,
        blocks,
    }
}

#[test]
fn every_layout_size_and_stride_gives_the_mean_of_each_block() {
    let sizes = [
        (1, 1),
        (7, 64),
        (64, 7),
        (8, 8),
        (9, 15),
        (17, 8),
        (31, 33),
        (333, 77),
        (1366, 41),
        (16_384, 9),
        (9, 16_384),
    ];
    let check = |layout: Layout| {
        for (width, height) in sizes {
            let row = width * layout.bytes;
            for stride in [row, row + 1, row.next_multiple_of(64)] {
                let length = stride * (height - 1) + row;
                let random = noise(length, 0x2545_F491);
                let mut barred = random.clone();
                for (y, line) in barred.chunks_mut(stride).enumerate() {
                    if y < height / 8 || y > height - height / 8 {
                        line.fill(0);
                    }
                }
                let steps = (0..length).map(|at| (at / 5 + at / stride) as u8).collect();
                let stripes = (0..length).map(|at| (at / stride % 2 * 255) as u8);
                for source in [random, barred, steps, stripes.collect(), vec![255; length]] {
                    let expected = pixel_by_pixel((width, height), |x, y| {
                        let at = y * stride + x * layout.bytes;
                        [layout.red, layout.green, layout.blue].map(|channel| source[at + channel])
                    });
                    let read = Picture::read(&source, (width, height), stride, layout);
                    assert!(
                        read == expected,
                        "{layout:?} {width}x{height} stride {stride}"
                    );
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for layout in LAYOUTS {
            scope.spawn(move || check(layout));
        }
    });
}

#[test]
fn a_picture_without_a_whole_block_is_empty() {
    for (width, height) in [(7, 1080), (1920, 7)] {
        let source = vec![255; width * height * 4];
        let read = Picture::read(&source, (width, height), width * 4, LAYOUTS[0]);
        assert!(read.blocks.is_empty());
    }
}

#[test]
fn the_size_limits_hold_at_their_edges() {
    for (width, height) in [(1, 1), (16_384, 2025), (2025, 16_384), (7680, 4320)] {
        assert_eq!(check_size(width, height), Ok(()));
    }
    for (width, height) in [(0, 1), (1, 0), (16_385, 1), (1, 16_385), (7681, 4320)] {
        assert!(check_size(width, height).is_err());
    }
}
