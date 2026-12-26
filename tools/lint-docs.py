#!/usr/bin/env python3
import argparse
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parent.parent
LONGEST_SENTENCE = 25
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
    if path.resolve().parent == ROOT / "docs" and not NUMBERED.fullmatch(path.name) and path.name != "user-guide.md":
        problems.append(f"{relative}: start the name with two digits and an underscore, such as 01_user-guide.md")
    for number, paragraph in prose(text):
        plain = readable(paragraph)
        for sentence in SENTENCE_END.split(plain):
            count = len(sentence.split())
            if count > LONGEST_SENTENCE:
                print(f"warning: {relative}:{number}: {count} words in a sentence, suggested maximum {LONGEST_SENTENCE}", file=sys.stderr)
        for pattern, message in HISTORY:
            if pattern.search(plain):
                problems.append(f"{relative}:{number}: {message}")
    return problems


def tracked():
    listed = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "*.md"], cwd=ROOT, capture_output=True, text=True, check=True)
    return [ROOT / name for name in listed.stdout.split("\0") if name and Path(name).name not in SKIPPED and (ROOT / name).exists()]


def main():
    parser = argparse.ArgumentParser(
        description="Keeps the Markdown files short: advisory sentence length, local links, no history, numbered guides in docs/.",
        epilog="Code blocks and tables are not counted. Prints each problem and exits with 1.",
    )
    parser.add_argument(
        "files",
        nargs="*",
        type=Path,
        metavar="FILE",
        help="check only these; left out, every Markdown file git knows or would add except the changelog "
        "(tools/lint-changelog.py) and generated ones",
    )
    paths = parser.parse_args().files or tracked()
    problems = []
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
