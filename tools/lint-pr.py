#!/usr/bin/env python3
import argparse
import os
import re
import sys
from pathlib import Path

TEMPLATE = Path(__file__).resolve().parents[1] / ".github/pull_request_template.md"
OPTIONAL = "Anything else a reviewer should know"
SMALL = ("Why", "What this changes", "How it was checked")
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


BLOCK = re.compile(r"\s*(?:[-*+]\s|\d+[.)]\s|[#>|<]|`{3}|~{3})")


def wrapped(text):
    text = re.sub(r"<!--.*?(?:-->|\Z)", "", text, flags=re.S)
    text = re.sub(r"^\s*(`{3,}|~{3,}).*?^\s*\1[^\n]*$", "", text, flags=re.S | re.M)
    lines = text.splitlines()
    return any(
        above.strip() and below.strip()
        and not re.match(r"\s*[#|<]", above) and not BLOCK.match(below)
        and not above.endswith(("  ", "\\"))
        for above, below in zip(lines, lines[1:])
    )


INTERFACE = "Interface parity"
FIELDS = ("Workflow", "Reference", "Behaviour", "Remaining differences", "Verification", "Missing evidence")
PLACEHOLDERS = {"", "todo", "tbd", "...", "…", "-", "?"}


def is_small(lines):
    for raw in lines:
        if raw.startswith("## "):
            return False
        if raw.rstrip().casefold() == "small change.":
            return True
    return False


def interface(lines):
    lines = list(lines)
    section = False
    found = {"unaffected": True} if is_small(lines) else {}
    for raw in lines:
        line = raw.strip()
        if raw.startswith("## "):
            section = raw[3:].strip() == INTERFACE
        elif section:
            if line.casefold().rstrip(".") == "no window change":
                found["unaffected"] = True
            elif line.startswith("- "):
                label, _, value = line[2:].partition(":")
                if label in FIELDS and value.strip().casefold() not in PLACEHOLDERS:
                    found[label] = value.strip()
    return found


def warnings(body):
    template = TEMPLATE.read_text(encoding="utf-8").splitlines()
    headings = [line[3:] for line in template if line.startswith("## ")]
    prompts = {line for line in template if line.startswith("- ")}
    answers = set()
    section = None
    unfinished = footer = routine = False
    lines = list(visible_lines(body))
    if is_small(lines):
        headings = [name for name in headings if name in SMALL]
    fields = interface(lines)
    if "unaffected" in fields:
        if len(fields) > 1:
            yield "Choose either No window change or a workflow comparison."
    else:
        gaps = [label for label in FIELDS if label not in fields]
        if gaps:
            yield "Complete Interface parity or write No window change. Missing " + ", ".join(gaps) + "."
    for index, raw in enumerate(lines):
        line = raw.strip()
        if line.startswith("## "):
            section = line[3:].strip()
        elif line in prompts and section != INTERFACE:
            if index + 1 == len(lines) or not lines[index + 1][0].isspace():
                unfinished = True
        elif FOOTER.match(line):
            footer = True
        elif line.casefold() not in {"todo", "tbd", "...", "…"}:
            answers.add(section)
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
        yield "Skip routine fmt, Clippy and test results."
    if wrapped(body):
        yield "Write each paragraph and list item on one line. GitHub shows every line break in a description."
    if footer:
        yield "Name each contributing AI model once and remove the generated footer."


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        usage="python3 tools/lint-pr.py < description.md",
        description="Checks a pull request description, read from standard input, against the template.",
        epilog="GitHub Actions gets warnings. Locally, any warning gives exit status 1.",
    )
    parser.parse_args()
    problems = list(warnings(sys.stdin.read()))
    if os.environ.get("GITHUB_ACTIONS") == "true":
        for problem in problems:
            print(f"::warning title=Pull request description::{problem}")
    else:
        for problem in problems:
            print(problem)
        sys.exit(bool(problems))
