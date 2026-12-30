#!/usr/bin/env python3
import re
import sys
from pathlib import Path

USAGE = """usage: python3 tools/release-notes.py VERSION

Prints the GitHub release notes of a version, made from its entry in CHANGELOG.md.

    python3 tools/release-notes.py 0.8.0 > notes.md
    gh release edit v0.8.0 --notes-file notes.md"""
REPO = "https://github.com/sknowledge1/Coldplate"

INTRO = (
    "Independent Linux fan and pump control for compatible Aqua Computer hardware. "
    "A beta, partly tested on a real OCTO, QUADRO and aquaero 6."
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
    image = f"Coldplate-{version}-x86_64.AppImage"
    flatpak = f"Coldplate-{version}.flatpak"
    sums = f"Coldplate-{version}-SHA256SUMS"
    return "\n".join([
        f"- `{image}`: make it executable and run it. Run it once with `--install-udev-rule` to set up device access."
        " It updates itself.",
        f"- `{flatpak}`: `flatpak install --user {flatpak}`.",
        f"- `{image}.zsync`: for AppImageUpdate.",
        f"- `{sums}`: checksums.",
        f"- `{sums}.minisig`: their signature, for the key in `packaging/release-key.pub`.",
    ])


def main():
    if len(sys.argv) != 2:
        sys.exit(USAGE)
    if sys.argv[1] in ("-h", "--help"):
        print(USAGE)
        return
    version = sys.argv[1].lstrip("v")
    body = entry(version)
    print(
        f"{INTRO}\n\n{body}\n\n### Downloads\n\n{downloads(version)}\n\n"
        f"[Changelog]({REPO}/blob/main/CHANGELOG.md) · [Tested on real hardware]({REPO}/blob/main/TESTED.md)"
    )


if __name__ == "__main__":
    main()
