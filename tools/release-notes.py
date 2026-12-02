#!/usr/bin/env python3
"""Prints the GitHub release notes of a version, made from its entry in CHANGELOG.md.

    python3 tools/release-notes.py 0.2.0 > notes.md
    gh release edit v0.2.0 --notes-file notes.md
"""

import re
import sys
from pathlib import Path

REPO = "https://github.com/sknowledge1/Coldplate"

INTRO = (
    "Independent Linux fan and pump control for compatible Aqua Computer hardware. "
    "A beta, tested with the OCTO, firmware 1021."
)
WARNING = (
    "> [!WARNING]\n"
    "> Coldplate controls cooling hardware. On the pump's page, set a safe minimum and fallback "
    "power and switch on *Never go below the minimum*. No warranty."
)
FOOTER = (
    "Not made, endorsed or supported by Aqua Computer GmbH & Co. KG. "
    "Aqua Computer and OCTO are their trademarks."
)


def entry(version):
    text = (Path(__file__).resolve().parent.parent / "CHANGELOG.md").read_text(encoding="utf-8")
    heading = re.compile(rf"^## \[{re.escape(version)}\] - \d{{4}}-\d{{2}}-\d{{2}}$", re.M)
    found = heading.search(text)
    if not found:
        sys.exit(f"CHANGELOG.md has no entry for {version}")
    rest = text[found.end() :]
    end = re.search(r"^(## |\[[^\]]+\]: )", rest, re.M)
    return (rest[: end.start()] if end else rest).strip()


def downloads(version):
    numbers = tuple(int(part) for part in re.match(r"(\d+)\.(\d+)\.(\d+)", version).groups())
    lines = [
        "- `Coldplate-x86_64.AppImage`: make it executable and run it; `--install-udev-rule` allows access to the device once."
        + (" It updates itself." if numbers >= (0, 1, 2) else ""),
        "- `Coldplate.flatpak`: `flatpak install --user Coldplate.flatpak`.",
    ]
    if numbers >= (0, 1, 2):
        lines.append("- `Coldplate-x86_64.AppImage.zsync`: for AppImageUpdate.")
    lines.append("- `SHA256SUMS`: checksums.")
    if numbers > (0, 2, 0):
        lines.append("- `SHA256SUMS.minisig`: their signature, for the key in `packaging/release-key.pub`.")
    return "\n".join(lines)


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: tools/release-notes.py VERSION")
    version = sys.argv[1].lstrip("v")
    body = entry(version)
    print(
        f"{INTRO}\n\n{WARNING}\n\n{body}\n\n### Downloads\n\n{downloads(version)}\n\n"
        f"[Changelog]({REPO}/blob/main/CHANGELOG.md) · [Tested on real hardware]({REPO}/blob/main/TESTED.md)\n\n"
        f"{FOOTER}"
    )


if __name__ == "__main__":
    main()
