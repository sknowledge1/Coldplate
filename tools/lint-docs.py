#!/usr/bin/env python3
import argparse
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parent.parent
NUMBERED = re.compile(r"\d{2}_[^/]+\.md")
SKIPPED = {"CHANGELOG.md", "THIRD-PARTY-NOTICES.md"}
HISTORY = [
    (re.compile(r"(^|[.!?]\s+)Before,"), '"Before, …": say what is, not what was'),
    (re.compile(r"\bused to\b"), '"used to": say what is, not what was'),
    (re.compile(r"\bpreviously\b", re.I), '"previously": say what is, not what was'),
    (re.compile(r"\bno longer\b"), '"no longer": say what is, not what was'),
]
TOTAL = 44100
LIMITS = {
    ".github/pull_request_template.md": 500,
    "AGENTS.md": 860,
    "CLAUDE.md": 6,
    "CONTRIBUTING.md": 1860,
    "CREDITS.md": 1080,
    "README.md": 1000,
    "SECURITY.md": 240,
    "TESTED.md": 1720,
    "collect_devices/README.md": 29,
    "docs/01_user-guide.md": 3400,
    "docs/02_automation-behaviour.md": 1680,
    "docs/04_home-assistant.md": 1820,
    "docs/05_telemetry.md": 360,
    "docs/06_architecture.md": 2620,
    "docs/07_translating.md": 420,
    "docs/08_releasing.md": 340,
    "docs/09_survey.md": 460,
    "docs/11_interface-design.md": 640,
    "docs/devices/adding-a-device.md": 520,
    "docs/devices/ampinel-protocol.md": 220,
    "docs/devices/aquaero-protocol.md": 3800,
    "docs/devices/aquaero4-protocol.md": 1720,
    "docs/devices/aquastream-protocol.md": 320,
    "docs/devices/aquastream-xt-protocol.md": 880,
    "docs/devices/d5next-protocol.md": 1960,
    "docs/devices/farbwerk-usb-protocol.md": 280,
    "docs/devices/farbwerk360-protocol.md": 1180,
    "docs/devices/guide.md": 1900,
    "docs/devices/highflow-protocol.md": 2060,
    "docs/devices/highflow-usb-protocol.md": 260,
    "docs/devices/leakshield-protocol.md": 580,
    "docs/devices/octo-protocol.md": 5860,
    "docs/devices/poweradjust3-protocol.md": 340,
    "docs/devices/quadro-protocol.md": 1840,
    "docs/user-guide.md": 15,
    "lang/de/glossary.md": 920,
    "tools/verify/README.md": 660,
}


def prose(text):
    in_code = False
    paragraph, start = [], 0
    for number, line in enumerate(text.split("\n"), start=1):
        stripped = line.strip()
        if stripped.startswith(("```", "~~~")):
            in_code = not in_code
            if paragraph:
                yield start, " ".join(paragraph)
                paragraph = []
            continue
        if in_code:
            continue
        new_block = (
            not stripped
            or stripped.startswith(("#", "|", "<", ">"))
            or re.match(r"^([-*+]|\d+\.)\s", stripped)
            or re.match(r"^\[[^\]]+\]:\s", stripped)
        )
        if new_block and paragraph:
            yield start, " ".join(paragraph)
            paragraph = []
        if not stripped or stripped.startswith(("#", "|", "<")) or re.match(r"^\[[^\]]+\]:\s", stripped):
            continue
        stripped = re.sub(r"^(>\s*)+", "", stripped)
        stripped = re.sub(r"^([-*+]|\d+\.)\s+(\[[ x]\]\s+)?", "", stripped)
        if not paragraph:
            start = number
        paragraph.append(stripped)
    if paragraph:
        yield start, " ".join(paragraph)


def readable(text):
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)
    return re.sub(r"`[^`]*`", "x", text)


def links(path, text):
    fenced = False
    for number, line in enumerate(text.splitlines(), 1):
        if line.strip().startswith(("```", "~~~")):
            fenced = not fenced
        if fenced:
            continue
        line = re.sub(r"`[^`]*`", "", line)
        for href in re.findall(r"\]\(([^ )]+)", line):
            target = urlsplit(href)
            if target.scheme or target.netloc or not target.path:
                continue
            name = unquote(target.path)
            file = ROOT / name.lstrip("/") if name.startswith("/") else path.parent / name
            if not file.resolve().is_relative_to(ROOT) or not file.exists():
                yield f"{path.relative_to(ROOT)}:{number}: missing local link {name}"


def check(path):
    relative = path.resolve().relative_to(ROOT).as_posix()
    text = path.read_text(encoding="utf-8")
    problems = list(links(path.resolve(), text))
    if path.resolve().parent == ROOT / "docs" and not NUMBERED.fullmatch(path.name) and path.name != "user-guide.md":
        problems.append(f"{relative}: start the name with two digits and an underscore, such as 01_user-guide.md")
    for number, paragraph in prose(text):
        plain = readable(paragraph)
        for pattern, message in HISTORY:
            if pattern.search(plain):
                problems.append(f"{relative}:{number}: {message}")
    return problems


def too_long(words, limits, total=None):
    for name, count in words.items():
        if name not in limits:
            yield f"{name}: {count} words and no limit; put the text in an existing page or add one to LIMITS"
        elif count > limits[name]:
            yield f"{name}: {count} words, limit {limits[name]}; cut text before adding more"
    if total is not None:
        for name in sorted(limits.keys() - words.keys()):
            yield f"{name}: gone; take it out of LIMITS"
        if sum(words.values()) > total:
            yield f"all pages: {sum(words.values())} words, limit {total}; cut text before adding more"


def self_test():
    limits = {"long.md": 3, "short.md": 3}
    pages = {"long.md": len("one word too many".split()), "short.md": len("this one fits".split())}
    assert [line.split(":")[0] for line in too_long(pages, limits, 7)] == ["long.md"]
    assert [line.split(":")[0] for line in too_long(pages | {"new.md": 1}, limits)] == ["long.md", "new.md"]
    assert [line.split(":")[0] for line in too_long({"short.md": 3}, limits, 2)] == ["long.md", "all pages"]


def tracked():
    listed = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "*.md"], cwd=ROOT, capture_output=True, text=True, check=True)
    return [ROOT / name for name in listed.stdout.split("\0") if name and Path(name).name not in SKIPPED and (ROOT / name).exists()]


def main():
    parser = argparse.ArgumentParser(
        description="Keeps the Markdown files short: a word limit per page and in total, local links, no history, numbered guides in docs/.",
        epilog="Words are counted as wc -w does, tables and code included. The total is checked without FILE. Prints each problem and exits with 1.",
    )
    parser.add_argument(
        "files",
        nargs="*",
        type=Path,
        metavar="FILE",
        help="check only these; left out, every Markdown file git knows or would add except the changelog "
        "(tools/lint-changelog.py) and generated ones",
    )
    files = parser.parse_args().files
    paths = files or tracked()
    self_test()
    words = {path.resolve().relative_to(ROOT).as_posix(): len(path.read_text(encoding="utf-8").split()) for path in paths}
    problems = list(too_long(words, LIMITS, None if files else TOTAL))
    for path in paths:
        problems.extend(check(path))
    for line in problems:
        print(line)
    if problems:
        print(f"{len(problems)} problem(s)", file=sys.stderr)
        sys.exit(1)
    print(f"{len(paths)} file(s): fine")


if __name__ == "__main__":
    main()
