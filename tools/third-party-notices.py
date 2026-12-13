#!/usr/bin/env python3
import json
import re
import sys
from pathlib import Path

USAGE = """Writes the third-party notices from cargo-about's JSON, each licence text once.

    python3 tools/third-party-notices.py about.json > THIRD-PARTY-NOTICES.md

Texts that differ only in title, copyright lines, web addresses, case, spacing and
punctuation are one text: it is printed once, with every crate's copyright lines listed
above it. A text read from a source file is the comment at its top, without the comment
signs. Any other text stays whole. tools/third-party-notices.sh runs this.
"""

INTRO = """\
# Third-party notices

Coldplate is built from the crates listed here. Each keeps its own licence;
the texts follow the list. Crates with the same text share one copy, each
with its own copyright lines above it. This file is written by
`tools/third-party-notices.sh`; do not edit it by hand.
"""
CODE = {".rs", ".c", ".h", ".cc", ".cpp", ".S", ".asm", ".pl", ".go", ".py"}
SLASHES = re.compile(r"^\s*//(?![/!]) ?")
STARS = re.compile(r"^\s*(?:/\*+|\*(?!/)) ?|\s*\*/\s*$")
NOTICE = re.compile(r"^\s*(?:Copyright\s*(?:\([cC]\)|©|\[?\d)|©\s*\d)")
BLANK_FORM = re.compile(r"<year>|yyyy|<name", re.I)
AUTOLINK = re.compile(r"<(?:[^\s<>]+@[^\s<>]+|https?://[^\s<>]+)>")
SPECIAL = re.compile(r"[\\`*_<]")
ADDRESS = re.compile(r"<https?://[^<>\n]+>|https?://[^\s<>\"')\]]+")


def words(text):
    return re.sub(r"[\W_]+", " ", ADDRESS.sub(" ", text)).strip().lower()


def top_comment(lines):
    if next(filter(str.strip, lines), "").lstrip().startswith("/*"):
        end = next((at for at, line in enumerate(lines) if "*/" in line), len(lines) - 1)
        return lines[: end + 1]
    kept = []
    for line in lines:
        if line.strip() and not SLASHES.match(line):
            break
        kept.append(line)
    return kept if any(line.strip() for line in kept) else lines


def plain(text, path):
    lines = [line.rstrip() for line in text.strip("\n").splitlines()]
    if path and Path(path).suffix in CODE:
        lines = top_comment(lines)
    filled = [line for line in lines if line.strip()]
    if filled and all(SLASHES.match(line) for line in filled):
        lines = [SLASHES.sub("", line) for line in lines]
    elif filled and filled[0].lstrip().startswith("/*") and filled[-1].endswith("*/"):
        lines = [STARS.sub("", line).rstrip() for line in lines]
    return lines


def is_notice(line):
    return bool(NOTICE.match(line)) and not BLANK_FORM.search(line)


def is_blank_form(line):
    return bool(re.match(r"\s*Copyright\b", line) and BLANK_FORM.search(line))


def is_title(line, spdx):
    return bool(re.fullmatch(rf"(?:the )?{spdx} licen[cs]e(?: {spdx})?", words(line)))


def squeeze(lines):
    kept = []
    for line in lines:
        if line.strip() or (kept and kept[-1].strip()):
            kept.append(line)
    return "\n".join(kept).strip("\n")


def escape(text):
    kept = []
    position = 0
    for link in AUTOLINK.finditer(text):
        kept.append(SPECIAL.sub(r"\\\g<0>", text[position : link.start()]))
        kept.append(link.group())
        position = link.end()
    kept.append(SPECIAL.sub(r"\\\g<0>", text[position:]))
    return "".join(kept)


def crate_line(crate):
    line = f"{crate['name']} {crate['version']}"
    if crate.get("repository"):
        line += f", {crate['repository']}"
    return line


def groups(licences):
    found = {}
    order = {}
    for licence in licences:
        order.setdefault(licence["id"], len(order))
        spdx = words(licence["id"])
        lines = plain(licence["text"], licence.get("source_path"))
        notices = tuple(" ".join(line.split()) for line in lines if is_notice(line))
        body = [line for line in lines if not is_notice(line) and not is_title(line, spdx)]
        crates = sorted((crate_line(use["crate"]) for use in licence["used_by"]), key=str.lower)
        filled = [line for line in body if not is_blank_form(line)]
        group = found.setdefault(
            (licence["id"], words(" ".join(filled))),
            {"id": licence["id"], "name": licence["name"], "texts": []},
        )
        group["texts"].append(
            {
                "notices": notices,
                "crates": crates,
                "whole": lines,
                "body": body,
                "forms": len(body) - len(filled),
            }
        )
    return sorted(
        found.values(),
        key=lambda group: (
            order[group["id"]],
            -sum(len(text["crates"]) for text in group["texts"]),
            min(text["crates"][0].lower() for text in group["texts"]),
        ),
    )


def used_by(group):
    if len(group["texts"]) == 1:
        return ["Used by:", ""] + [f"- {crate}" for crate in group["texts"][0]["crates"]]
    by_notice = {}
    for text in group["texts"]:
        by_notice.setdefault(text["notices"], []).extend(text["crates"])
    out = ["Used by, under each copyright line:", ""]
    first_crate = lambda item: min(map(str.lower, item[1]))
    for notices, crates in sorted(by_notice.items(), key=first_crate):
        out.append("- " + (escape("; ".join(notices)) or "No copyright line given"))
        out.extend(f"  - {crate}" for crate in sorted(set(crates), key=str.lower))
    return out


def render(about):
    out = [INTRO, "## Crates by licence", ""]
    out.extend(f"- {row['name']} ({row['id']}): {row['count']}" for row in about["overview"])
    printed = {}
    heading = None
    for group in groups(about["licenses"]):
        if group["name"] != heading:
            heading = group["name"]
            out.extend(["", f"## {heading}"])
        out.append("")
        out.extend(used_by(group))
        if len(group["texts"]) > 1:
            shown = min(group["texts"], key=lambda text: (text["forms"], -len(text["crates"])))
            text = squeeze(shown["body"])
        else:
            text = squeeze(group["texts"][0]["whole"])
        if words(text) in printed:
            out.extend(["", f"The text is the same as under “{printed[words(text)]}” above."])
            continue
        printed[words(text)] = heading
        fence = "```"
        while fence in text:
            fence += "`"
        out.extend(["", f"{fence}text", text, fence])
    return "\n".join(out) + "\n"


def main():
    if len(sys.argv) != 2:
        sys.exit(USAGE)
    if sys.argv[1] in ("-h", "--help"):
        sys.stdout.write(USAGE)
        return
    about = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    sys.stdout.write(render(about))


if __name__ == "__main__":
    main()
