#!/usr/bin/env python3
"""Check a pull request description against the template.

    python3 tools/lint-pr.py [--window] < description.md

GitHub Actions gets warnings. Locally, any warning gives exit status 1.
"""

import argparse
import os
import re
import sys
from pathlib import Path

TEMPLATE = Path(__file__).resolve().parents[1] / ".github/pull_request_template.md"
OPTIONAL = "Anything else a reviewer should know"
IMAGE = re.compile(r"""(?:!\[[^\[\]]*\]\(\s*|<img\b[^<>]*?\bsrc\s*=\s*["']?)([^\s)"'>]+)""", re.I)
FOOTER = re.compile(r"^🤖\s*Generated (with|by)\b", re.I)


def visible_lines(text):
    fence = ""
    for raw in re.sub(r"<!--.*?(?:-->|\Z)", "", text, flags=re.S).splitlines():
        line = raw.strip()
        if fence:
            if line.startswith(fence) and not line.strip(fence[0]):
                fence = ""
            elif line:
                yield "    code"
        elif match := re.match(r"`{3,}|~{3,}", line):
            fence = match.group()
        elif line:
            yield raw


def warnings(body, window):
    template = TEMPLATE.read_text(encoding="utf-8").splitlines()
    headings = [line[3:] for line in template if line.startswith("## ")]
    prompts = {line for line in template if line.startswith("- ")}
    answers = set()
    pictures = set()
    section = None
    unfinished = footer = routine = False
    lines = list(visible_lines(body))
    for index, raw in enumerate(lines):
        line = raw.strip()
        if line.startswith("## "):
            section = line[3:].strip()
        elif line in prompts:
            if index + 1 == len(lines) or not lines[index + 1][0].isspace():
                unfinished = True
        elif FOOTER.match(line):
            footer = True
        elif line.casefold() not in {"todo", "tbd", "...", "…"}:
            answers.add(section)
            pictures.update(IMAGE.findall(line))
            if section == "How it was checked":
                words = set(re.findall(r"\w+", line.lower()))
                if {"fmt", "clippy"} <= words and words & {"test", "tests"} and words & {"pass", "passed"}:
                    routine = True

    missing = [name for name in headings if name != OPTIONAL and name not in answers]
    if missing:
        yield "Fill in these sections from the pull request template: " + ", ".join(missing) + "."
    if unfinished and "How it was checked" in answers:
        yield "Complete the checks list or replace it with a summary if no device was involved."
    if routine:
        yield "Skip routine fmt, Clippy and test results already shown in CI."
    if footer:
        yield "Name each contributing AI model once and remove the generated footer."
    if window and len(pictures) < 2:
        yield "If the window changed, upload labelled before and after --demo pictures to the description."


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Check a pull request description from standard input.")
    parser.add_argument("--window", action="store_true", help="look for before and after pictures")
    args = parser.parse_args()
    problems = list(warnings(sys.stdin.read(), args.window))
    if os.environ.get("GITHUB_ACTIONS") == "true":
        for problem in problems:
            print(f"::warning title=Pull request description::{problem}")
    else:
        for problem in problems:
            print(problem)
        sys.exit(bool(problems))
