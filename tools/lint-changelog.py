#!/usr/bin/env python3
"""Checks CHANGELOG.md against Common Changelog (common-changelog.org) and keeps it short.

    python3 tools/lint-changelog.py [CHANGELOG.md]

Prints each problem with its line number and exits with 1 if there is one.
"""

import re
import sys
from pathlib import Path

REPO = "https://github.com/sknowledge1/Coldplate"
GROUPS = ["Changed", "Added", "Removed", "Fixed"]
# Short: the change itself, without its references, fits on one line.
LONGEST_CHANGE = 90
MOST_CHANGES = 25

SEMVER = r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z.-]+))?"
RELEASE = re.compile(rf"^## \[({SEMVER})\] - (\d{{4}}-\d{{2}}-\d{{2}})$")
DEFINITION = re.compile(r"^\[([^\]]+)\]: (\S+)$")
NOTICE = re.compile(r"^_[^_].*[^_]_$")
COMMIT = re.compile(rf"^\[`([0-9a-f]{{7,40}})`\]\({re.escape(REPO)}/commit/([0-9a-f]{{7,40}})\)$")
TICKET = re.compile(rf"^\[#(\d+)\]\({re.escape(REPO)}/(issues|pull)/(\d+)\)$")
PREFIX = re.compile(r"^\*\*(Breaking|[A-Z][\w ]*(?: \(breaking\))?):\*\* ")
COMMIT_STYLE = re.compile(r"^[a-z]+(\([^)]*\))?!?: ")
# Words ending in -s or -ed that are still the imperative.
IMPERATIVE_EXCEPTIONS = {"Access", "Bias", "Bring", "Focus", "Pass", "Press", "Process", "Embed", "Feed", "Need", "Seed", "Speed", "Shed"}


def version_key(text):
    major, minor, patch, pre = re.fullmatch(SEMVER, text).groups()
    numbers = (int(major), int(minor), int(patch))
    if pre is None:
        return numbers + ((1,),)
    parts = tuple((0, int(part), "") if part.isdigit() else (1, 0, part) for part in pre.split("."))
    return numbers + ((0,) + parts,)


def split_references(item):
    """Splits '<change> (<refs>)' into the change and its references, or returns None."""
    if not item.endswith(")"):
        return None
    depth = 0
    for index in range(len(item) - 1, -1, -1):
        if item[index] == ")":
            depth += 1
        elif item[index] == "(":
            depth -= 1
            if depth == 0:
                inside = item[index + 1 : -1]
                if inside.startswith(("[`", "[#")):
                    return item[:index].rstrip(), inside
                return None
    return None


def check(path):
    lines = Path(path).read_text(encoding="utf-8").split("\n")
    problems = []

    def problem(number, text):
        problems.append(f"{path}:{number}: {text}")

    if Path(path).name != "CHANGELOG.md":
        problem(1, "the file must be called CHANGELOG.md")
    if not lines or lines[0] != "# Changelog":
        problem(1, 'the file must start with "# Changelog"')

    releases = []
    definitions = {}
    release = None
    group = None
    seen_groups = []
    notice_seen = False
    last_kind = None

    for number, line in enumerate(lines[1:], start=2):
        if not line.strip():
            continue
        if line != line.rstrip():
            problem(number, "trailing spaces")
        definition = DEFINITION.match(line)
        if definition:
            definitions[definition.group(1)] = (number, definition.group(2))
            release = None
            continue
        if definitions:
            problem(number, "nothing may follow the link definitions at the end")
            continue
        if line.startswith("## "):
            match = RELEASE.match(line)
            if not match:
                problem(number, 'a release heading is "## [1.2.3] - YYYY-MM-DD"; there is no Unreleased section')
                release = None
                continue
            if release is not None and not release["groups"] and not release["notice"]:
                problem(release["line"], "a release needs change groups, or a notice that says why there are none")
            release = {"line": number, "version": match.group(1), "date": match.group(6), "groups": [], "notice": False}
            releases.append(release)
            group = None
            seen_groups = []
            notice_seen = False
            last_kind = "release"
            continue
        if release is None:
            problem(number, "only releases may follow the title")
            continue
        if line.startswith("### "):
            name = line[4:]
            if name not in GROUPS:
                problem(number, f'a change group is one of {", ".join(GROUPS)}, not "{name}"')
            elif name in seen_groups:
                problem(number, f'"{name}" appears twice in this release')
            elif seen_groups and GROUPS.index(name) < GROUPS.index(seen_groups[-1]):
                problem(number, f"change groups go in the order {', '.join(GROUPS)}")
            if name in GROUPS:
                seen_groups.append(name)
            group = {"name": name, "line": number, "items": 0, "plain_seen": False}
            release["groups"].append(group)
            last_kind = "group"
            continue
        if line.startswith("#"):
            problem(number, "only ## releases and ### change groups are allowed as headings")
            continue
        if NOTICE.match(line):
            if last_kind != "release":
                problem(number, "a notice comes right after the release heading")
            if notice_seen:
                problem(number, "a release has at most one notice")
            if re.search(r"[.!?] [A-Z]", line[1:-1]):
                problem(number, "a notice is a single sentence")
            notice_seen = True
            release["notice"] = True
            last_kind = "notice"
            continue
        if line.startswith("- "):
            if group is None:
                problem(number, "a change belongs under a ### change group")
                continue
            group["items"] += 1
            last_kind = "item"
            check_item(number, line[2:], group, problem)
            continue
        if line.startswith(("  ", "\t")):
            problem(number, "each change is one line; no continuation lines or nested lists")
            continue
        problem(number, "only a notice, change groups and their lists may be in a release")

    if release is not None and not release["groups"] and not release["notice"]:
        problem(release["line"], "a release needs change groups, or a notice that says why there are none")

    for item in releases:
        changes = sum(group["items"] for group in item["groups"])
        if changes > MOST_CHANGES:
            problem(item["line"], f"{changes} changes; keep a release to {MOST_CHANGES} at most by merging related ones")
        for group in item["groups"]:
            if group["items"] == 0:
                problem(group["line"], "a change group needs at least one change")

    versions = [item["version"] for item in releases]
    for item in releases:
        if versions.count(item["version"]) > 1:
            problem(item["line"], f"{item['version']} appears more than once")
    for earlier, later in zip(releases, releases[1:]):
        if version_key(earlier["version"]) < version_key(later["version"]):
            problem(later["line"], "releases go latest first, by version")
    for item in releases:
        link = definitions.get(item["version"])
        wanted = f"{REPO}/releases/tag/v{item['version']}"
        if link is None:
            problem(item["line"], f"add the link definition [{item['version']}]: {wanted}")
        elif link[1] != wanted:
            problem(link[0], f"the link of {item['version']} must be {wanted}")
    for name, (number, _) in definitions.items():
        if name not in versions:
            problem(number, f"[{name}] is defined but no release uses it")

    return problems


def check_item(number, item, group, problem):
    if "\n" in item:
        problem(number, "each change is one line")
    split = split_references(item)
    if split is None:
        problem(number, "end each change with its references in parentheses: ([`abc1234`](…/commit/abc1234)) or ([#12](…/pull/12))")
        change = item
    else:
        change, references = split
        refs = re.split(r", |; ", references)
        for ref in refs:
            commit = COMMIT.match(ref)
            ticket = TICKET.match(ref)
            if commit:
                if not commit.group(2).startswith(commit.group(1)):
                    problem(number, f"the commit {commit.group(1)} links to another commit")
            elif ticket:
                if ticket.group(1) != ticket.group(3):
                    problem(number, f"#{ticket.group(1)} links to another number")
            elif not re.fullmatch(r"[A-Z][\w .'-]+", ref):
                problem(number, f'"{ref}" is not a reference to a commit, issue or pull request in {REPO}')

    breaking = False
    prefix = PREFIX.match(change)
    if prefix:
        breaking = "reaking" in prefix.group(1)
        change = change[prefix.end() :]
    if breaking and group["plain_seen"]:
        problem(number, "breaking changes go first in their group")
    if not breaking:
        group["plain_seen"] = True

    if COMMIT_STYLE.match(change):
        problem(number, 'no commit-style prefixes such as "fix:"')
    words = change.split()
    if not words:
        problem(number, "a change needs words")
        return
    verb = words[0].strip("`*")
    if not verb[:1].isupper():
        problem(number, f'start with a capitalised verb in the imperative, not "{verb}"')
    elif verb not in IMPERATIVE_EXCEPTIONS and (
        verb.endswith(("ed", "ing")) or (verb.endswith("s") and not verb.endswith(("ss", "us", "is")))
    ):
        problem(number, f'start with the imperative ("Add", "Fix"), not "{verb}"')
    plain = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", change)
    if len(plain) > LONGEST_CHANGE:
        problem(number, f"{len(plain)} characters; keep a change to {LONGEST_CHANGE} at most, references not counted")


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else str(Path(__file__).resolve().parent.parent / "CHANGELOG.md")
    problems = check(path)
    for line in problems:
        print(line)
    if problems:
        print(f"{len(problems)} problem(s). The rules: https://common-changelog.org", file=sys.stderr)
        sys.exit(1)
    print(f"{path}: fine")


if __name__ == "__main__":
    main()
