#!/usr/bin/env python3
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parent.parent
FROM = ROOT / "crates/coldplate-ui/ui/fonts"
TO = ROOT / "crates/coldplate-engine/src/web"
WEIGHTS = ["Regular", "SemiBold"]
KEPT = [
    (0x20, 0x7E),
    (0xA0, 0x17F),
    (0x218, 0x21B),
    (0x2010, 0x2015),
    (0x2018, 0x201E),
    (0x2020, 0x2022),
    (0x2026, 0x2026),
    (0x2030, 0x2030),
    (0x2032, 0x2033),
    (0x2039, 0x203A),
    (0x20AC, 0x20AC),
    (0x2190, 0x2193),
    (0x2212, 0x2212),
    (0x2248, 0x2248),
    (0x2260, 0x2260),
    (0x2264, 0x2265),
]


def main():
    letters = [letter for first, last in KEPT for letter in range(first, last + 1)]
    for weight in WEIGHTS:
        options = subset.Options()
        options.layout_features = ["*"]
        options.hinting = False
        options.flavor = "woff2"
        font = TTFont(FROM / f"NotoSans-{weight}.ttf")
        cut = subset.Subsetter(options)
        cut.populate(unicodes=letters)
        cut.subset(font)
        path = TO / f"NotoSans-{weight}.woff2"
        subset.save_font(font, path, options)
        print(f"wrote {path.relative_to(ROOT)}: {path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
