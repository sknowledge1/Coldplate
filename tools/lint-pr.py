#!/usr/bin/env python3
import argparse
import re
import sys
from pathlib import Path

TEMPLATE = Path(__file__).resolve().parents[1] / ".github/pull_request_template.md"
RENAMED = {"What this changes": "What", "How it was checked": "Checked"}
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


BLOCK = re.compile(r"\s*(?:[-*+]\s|\d+[.)]\s|#{1,6}\s|[>|<]|`{3}|~{3}|\[[^\]]+\]:)")


def wrapped(text):
    text = re.sub(r"<!--.*?(?:-->|\Z)", "", text, flags=re.S)
    text = re.sub(r"^\s*(`{3,}|~{3,}).*?^\s*\1[^\n]*$", "", text, flags=re.S | re.M)
    lines = text.splitlines()
    return any(
        above.strip() and below.strip()
        and not re.match(r"\s*(?:#{1,6}\s|[|<])", above) and not BLOCK.match(below)
        and not above.endswith(("  ", "\\"))
        for above, below in zip(lines, lines[1:])
    )


FIELDS = ("Reference", "Remaining differences", "Missing evidence")
PARITY = re.compile(rf"no window change\.?$|- ({'|'.join(FIELDS)}):", re.I)
PLACEHOLDERS = {"", "todo", "tbd", "...", "…", "-", "?"}


def interface(lines):
    found = {}
    for raw in lines:
        line = raw.strip()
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
    unfinished = False
    lines = list(visible_lines(body))
    fields = interface(lines)
    if "unaffected" in fields:
        if len(fields) > 1:
            yield "Choose either No window change or the comparison with the Windows software."
    else:
        gaps = [label for label in FIELDS if label not in fields]
        if gaps:
            yield "Compare the changed page with the Windows software or write No window change. Missing " + ", ".join(gaps) + "."
    for index, raw in enumerate(lines):
        line = raw.strip()
        if line.startswith("## "):
            section = RENAMED.get(line[3:].strip(), line[3:].strip())
        elif line in prompts and line[2:].rstrip(":") not in FIELDS:
            if index + 1 == len(lines) or not lines[index + 1][0].isspace():
                unfinished = True
        elif line.casefold() not in PLACEHOLDERS and not PARITY.match(line) and not FOOTER.match(line):
            answers.add(section)

    missing = [name for name in headings if name != "Window comparison" and name not in answers]
    if missing:
        yield "Fill in these sections from the pull request template: " + ", ".join(missing) + "."
    if unfinished and "Checked" in answers:
        yield "Complete the checks list or replace it with a summary if no device was involved."
    if any(re.search(r"<img\b|!\[[^\]]*\]\s*[(\[]", line, re.I) for line in lines):
        yield "Keep screenshots private. Describe the result in words."
    if wrapped(body):
        yield "Write each paragraph and list item on one line. GitHub shows every line break in a description."


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        usage="python3 tools/lint-pr.py < description.md",
        description="Checks a pull request description, read from standard input, against the template.",
        epilog="Any warning gives exit status 1.",
    )
    parser.parse_args()
    problems = list(warnings(sys.stdin.read()))
    for problem in problems:
        print(problem)
    sys.exit(bool(problems))
