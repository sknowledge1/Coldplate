#!/usr/bin/env python3
import re
import sys
from pathlib import Path

USAGE = """usage: python3 tools/release-notes.py VERSION

Prints the GitHub release notes of a version, made from its entry in CHANGELOG.md.

    python3 tools/release-notes.py 0.2.0 > notes.md
    gh release edit v0.2.0 --notes-file notes.md"""
REPO = "https://github.com/sknowledge1/Coldplate"

INTRO = (
    "Independent Linux fan and pump control for compatible Aqua Computer hardware. "
    "A beta, partly tested on a real OCTO, QUADRO and aquaero 5 or 6."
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
    named = numbers > (0, 6, 1)
    image = f"Coldplate-{version}-x86_64.AppImage" if named else "Coldplate-x86_64.AppImage"
    flatpak = f"Coldplate-{version}.flatpak" if named else "Coldplate.flatpak"
    sums = f"Coldplate-{version}-SHA256SUMS" if named else "SHA256SUMS"
    lines = [
        f"- `{image}`: make it executable and run it; `--install-udev-rule` allows access to the device once."
        + (" It updates itself." if numbers >= (0, 1, 2) else ""),
        f"- `{flatpak}`: `flatpak install --user {flatpak}`.",
    ]
    if numbers >= (0, 1, 2):
        lines.append(f"- `{image}.zsync`: for AppImageUpdate.")
    if numbers > (0, 3, 1):
        lines.append(f"- `{image}.cdx.json`: what the AppImage is built from, as a CycloneDX SBOM.")
    lines.append(f"- `{sums}`: checksums.")
    if numbers > (0, 2, 0):
        lines.append(f"- `{sums}.minisig`: their signature, for the key in `packaging/release-key.pub`.")
    return "\n".join(lines)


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
