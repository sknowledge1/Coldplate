#!/usr/bin/env python3
import argparse
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parent.parent
LONGEST_SENTENCE = 25
DEFAULT_BUDGET = 500
BUDGETS = {
    "AGENTS.md": 650,
    "README.md": 800,
    "CONTRIBUTING.md": 1000,
    "CREDITS.md": 150,
    "TESTED.md": 175,
    "assets/icons/flow-window/README.md": 120,
    "lang/de/glossary.md": 700,
    "docs/01_user-guide.md": 1750,
    "docs/06_architecture.md": 3300,
    "docs/02_automation-behaviour.md": 2400,
    "docs/03_page-editing.md": 850,
    "docs/07_translating.md": 900,
    "docs/devices/octo-protocol.md": 2300,
    "docs/devices/highflow-protocol.md": 1150,
    "docs/devices/farbwerk360-protocol.md": 800,
    "docs/devices/quadro-protocol.md": 600,
    "docs/devices/d5next-protocol.md": 300,
    "docs/devices/aquaero-protocol.md": 450,
    "docs/devices/leakshield-protocol.md": 300,
    "docs/devices/adding-a-device.md": 350,
}
NUMBERED = re.compile(r"\d{2}_[^/]+\.md")
SKIPPED = {"CHANGELOG.md", "THIRD-PARTY-NOTICES.md"}
HISTORY = [
    (re.compile(r"(^|[.!?]\s+)Before,"), '"Before, …": say what is, not what was'),
    (re.compile(r"\bused to\b"), '"used to": say what is, not what was'),
    (re.compile(r"\bpreviously\b", re.I), '"previously": say what is, not what was'),
    (re.compile(r"\bno longer\b"), '"no longer": say what is, not what was'),
]
SENTENCE_END = re.compile(r"(?<=[.!?])[\"'”)]*\s+(?=[A-Z0-9\"'„“(`*_\[])")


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
    if path.resolve().parent == ROOT / "docs" and not NUMBERED.fullmatch(path.name):
        problems.append(f"{relative}: start the name with two digits and an underscore, such as 01_user-guide.md")
    words = 0
    for number, paragraph in prose(text):
        plain = readable(paragraph)
        words += len(plain.split())
        for sentence in SENTENCE_END.split(plain):
            count = len(sentence.split())
            if count > LONGEST_SENTENCE:
                problems.append(f"{relative}:{number}: a sentence of {count} words; split it (at most {LONGEST_SENTENCE}): {sentence[:60]}…")
        for pattern, message in HISTORY:
            if pattern.search(plain):
                problems.append(f"{relative}:{number}: {message}")
    budget = BUDGETS.get(relative, DEFAULT_BUDGET)
    if words > budget:
        print(f"warning: {relative}: {words} words of prose, suggested budget {budget}", file=sys.stderr)
    return problems, words


def tracked():
    listed = subprocess.run(["git", "ls-files", "-z", "*.md"], cwd=ROOT, capture_output=True, text=True, check=True)
    return [ROOT / name for name in listed.stdout.split("\0") if name and Path(name).name not in SKIPPED]


def main():
    parser = argparse.ArgumentParser(
        description="Keeps the Markdown files short: advisory word budgets, local links, short sentences, no history, numbered guides in docs/.",
        epilog="Code blocks and tables are not counted. Prints each problem and exits with 1.",
    )
    parser.add_argument(
        "files",
        nargs="*",
        type=Path,
        metavar="FILE",
        help="check only these; left out, every tracked Markdown file except the changelog "
        "(tools/lint-changelog.py) and generated ones",
    )
    paths = parser.parse_args().files or tracked()
    problems = []
    for path in paths:
        found, _ = check(path)
        problems.extend(found)
    for line in problems:
        print(line)
    if problems:
        print(f"{len(problems)} problem(s)", file=sys.stderr)
        sys.exit(1)
    print(f"{len(paths)} file(s): fine")


if __name__ == "__main__":
    main()
