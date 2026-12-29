#!/usr/bin/env python3
import re
import sys
from pathlib import Path

USAGE = """usage: python3 tools/set-version.py VERSION

Sets the version of the next release in Cargo.toml, both lock files, README.md, the user
guide and the telemetry page, and prints each changed line. Sentences about older versions stay.
Left to you: the release in packaging/*.metainfo.xml, CHANGELOG.md and tools/third-party-notices.sh."""
ROOT = Path(__file__).resolve().parent.parent
NUMBER = r"\d+\.\d+\.\d+"
PLACES = {
    "Cargo.toml": r'^(version = "){old}(?="$)',
    "Cargo.lock": r'^(name = "coldplate[a-z0-9-]*"\nversion = "){old}(?="$)',
    "fuzz/Cargo.lock": r'^(name = "coldplate[a-z0-9-]*"\nversion = "){old}(?="$)',
} | dict.fromkeys(
    ("README.md", "docs/01_user-guide.md", "docs/05_telemetry.md"),
    r"(Coldplate-|/v|\[|\bthe ){old}(?=-x86_64|\.flatpak|/|\]\(| beta)",
)


def planned(new):
    old = re.search(rf'^version = "({NUMBER})"$', (ROOT / "Cargo.toml").read_text("utf-8"), re.M)[1]
    if not re.fullmatch(NUMBER, new) or new == old:
        sys.exit(f"give a new version like 1.2.3, now it is {old}")
    files = {}
    for name, place in PLACES.items():
        before = (ROOT / name).read_text("utf-8")
        after, count = re.subn(place.replace("{old}", re.escape(old)), rf"\g<1>{new}", before, flags=re.M)
        if not count:
            sys.exit(f"{name} does not name {old} where expected, nothing was changed")
        files[name] = before, after
    return files


def main():
    if len(sys.argv) != 2 or sys.argv[1] in ("-h", "--help"):
        sys.exit(USAGE)
    for name, (before, after) in planned(sys.argv[1].removeprefix("v")).items():
        (ROOT / name).write_text(after, "utf-8")
        for number, (was, now) in enumerate(zip(before.split("\n"), after.split("\n")), 1):
            if was != now:
                print(f"{name}:{number}: {now}")


if __name__ == "__main__":
    main()
