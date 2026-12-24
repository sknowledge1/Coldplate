#!/usr/bin/env python3
import argparse
import difflib
import json
import re
import sys
import unicodedata
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LANG = ROOT / "lang"
DOMAIN = "coldplate-ui"
TEMPLATE = LANG / f"{DOMAIN}.pot"
LANGUAGES = LANG / "LINGUAS"

PLAIN = {"tr", "trf", "tr_static", "tr_later"}
COUNTED = "trn"
WITH_CONTEXT = {"trc", "trc_static"}

NOTE = "i18n:"
SCRIPT = "crates/coldplate-engine/src/web/page.js"
SCRIPT_CALL = re.compile(r"(?<![\w.])(trc|trf|tr)\(")
SCRIPT_NOTE = re.compile(r"^\s*//\s*i18n:\s*(.*?)\s*$")

TWO_FORMS = "nplurals=2; plural=(n != 1);"
PLURAL_FORMS = {
    "fr": "nplurals=2; plural=(n > 1);",
    "ja": "nplurals=1; plural=0;",
    "ko": "nplurals=1; plural=0;",
    "zh": "nplurals=1; plural=0;",
}

NEAR_ENOUGH = 0.6
SHORT_ROOM = 10
PLACE = re.compile(r"\{\{|\}\}|\{[^{}]*\}")
ENDS = {".": ".", "\u3002": ".", "\u2026": "\u2026", ":": ":", "\uff1a": ":",
        "?": "?", "\uff1f": "?", "!": "!", "\uff01": "!"}


class Problem(Exception):
    pass


def rust_string(source, start, where):
    text = []
    at = start + 1
    while True:
        if at >= len(source):
            raise Problem(f"{where}: a string does not end")
        char = source[at]
        if char == '"':
            return "".join(text), at + 1
        if char != "\\":
            text.append(char)
            at += 1
            continue
        escape = source[at + 1]
        at += 2
        if escape in "\r\n":
            while at < len(source) and source[at] in " \t\r\n":
                at += 1
        elif escape == "x":
            text.append(chr(int(source[at : at + 2], 16)))
            at += 2
        elif escape == "u":
            end = source.index("}", at)
            text.append(chr(int(source[at + 1 : end].replace("_", ""), 16)))
            at = end + 1
        else:
            plain = {"n": "\n", "r": "\r", "t": "\t", "0": "\0"}
            text.append(plain.get(escape, escape))


def rust_tokens(source, where):
    at = 0
    line = 1
    length = len(source)
    while at < length:
        char = source[at]
        if char == "\n":
            line += 1
            at += 1
        elif char.isspace():
            at += 1
        elif source.startswith("//", at):
            end = source.find("\n", at)
            end = length if end < 0 else end
            comment = source[at:end].lstrip("/!").strip()
            if comment.startswith(NOTE):
                yield "note", comment[len(NOTE) :].strip(), line
            at = end
        elif source.startswith("/*", at):
            depth = 1
            end = at + 2
            while depth and end < length:
                if source.startswith("/*", end):
                    depth += 1
                    end += 2
                elif source.startswith("*/", end):
                    depth -= 1
                    end += 2
                else:
                    end += 1
            line += source.count("\n", at, end)
            at = end
        elif char == '"':
            text, end = rust_string(source, at, f"{where}:{line}")
            yield "text", text, line
            line += source.count("\n", at, end)
            at = end
        elif char == "'":
            if source.startswith("\\", at + 1):
                at = source.index("'", at + 3) + 1
            elif source.startswith("'", at + 2):
                at += 3
            else:
                at += 1
        elif char.isalpha() or char == "_":
            end = at + 1
            while end < length and (source[end].isalnum() or source[end] == "_"):
                end += 1
            word = source[at:end]
            raw = re.match(r'(#*)"', source[end:]) if word in ("r", "br", "cr") else None
            if raw:
                closing = '"' + raw.group(1)
                begin = end + len(raw.group(0))
                finish = source.find(closing, begin)
                if finish < 0:
                    raise Problem(f"{where}:{line}: a raw string does not end")
                yield "text", source[begin:finish], line
                line += source.count("\n", at, finish)
                at = finish + len(closing)
            elif word in ("b", "c") and source.startswith('"', end):
                _, finish = rust_string(source, end, f"{where}:{line}")
                yield "sign", "…", line
                line += source.count("\n", at, finish)
                at = finish
            else:
                yield "word", word, line
                at = end
        else:
            yield "sign", char, line
            at += 1


def without_tests(tokens):
    kept = []
    modules = []
    marker = [("sign", "#"), ("sign", "["), ("word", "cfg"), ("sign", "("),
              ("word", "test"), ("sign", ")"), ("sign", "]"), ("word", "mod")]
    at = 0
    while at < len(tokens):
        after = at + len(marker)
        if [token[:2] for token in tokens[at:after]] != marker or after + 1 >= len(tokens):
            kept.append(tokens[at])
            at += 1
            continue
        name = tokens[after][1]
        at = after + 2
        if tokens[after + 1][:2] == ("sign", ";"):
            modules.append(name)
            continue
        depth = 1
        while at < len(tokens) and depth:
            if tokens[at][:2] == ("sign", "{"):
                depth += 1
            elif tokens[at][:2] == ("sign", "}"):
                depth -= 1
            at += 1
    return kept, modules


def notes_above(notes, line):
    found = []
    line -= 1
    while line in notes:
        found.insert(0, notes[line])
        line -= 1
    return found


class Texts:
    def __init__(self):
        self.found = {}

    def add(self, where, context, text, many, notes):
        if not text:
            raise Problem(f"{where}: an empty text cannot be translated")
        entry = self.found.setdefault(
            (context, text), {"many": many, "files": set(), "notes": []}
        )
        if entry["many"] != many:
            raise Problem(
                f"{where}: {text!r} is used both with and without a count, or with "
                "two wordings for many; a catalogue can hold only one of them"
            )
        entry["files"].add(where.split(":")[0])
        for note in notes:
            if note not in entry["notes"]:
                entry["notes"].append(note)


def read_rust(where, tokens, texts):
    notes = {line: value for kind, value, line in tokens if kind == "note"}
    tokens = [token for token in tokens if token[0] != "note"]

    def is_sign(index, sign):
        return index < len(tokens) and tokens[index][:2] == ("sign", sign)

    def text_at(index):
        if index < len(tokens) and tokens[index][0] == "text":
            return tokens[index][1]
        return None

    for index, (kind, word, line) in enumerate(tokens):
        if kind != "word" or not is_sign(index + 1, "("):
            continue
        if word not in PLAIN and word != COUNTED and word not in WITH_CONTEXT:
            continue
        if index and tokens[index - 1][:2] in (("word", "fn"), ("sign", ".")):
            continue
        first = text_at(index + 2)
        if first is None:
            continue
        place = f"{where}:{line}"
        above = notes_above(notes, line)
        if word in PLAIN:
            if not (is_sign(index + 3, ",") or is_sign(index + 3, ")")):
                raise Problem(f"{place}: {word}(...) takes one text, written out in full")
            texts.add(place, "", first, None, above)
            continue
        second = text_at(index + 4) if is_sign(index + 3, ",") else None
        if second is None:
            raise Problem(f"{place}: {word}(...) takes two texts, written out in full")
        if word == COUNTED:
            texts.add(place, "", first, second, above)
        else:
            texts.add(place, first, second, None, above)


def slint_tokens(source, where):
    at = 0
    line = 1
    length = len(source)
    while at < length:
        char = source[at]
        if char == "\n":
            line += 1
            at += 1
        elif char.isspace():
            at += 1
        elif source.startswith("//", at):
            end = source.find("\n", at)
            end = length if end < 0 else end
            comment = source[at:end].lstrip("/").strip()
            if comment.startswith(NOTE):
                yield "note", comment[len(NOTE) :].strip(), line
            at = end
        elif source.startswith("/*", at):
            end = source.find("*/", at + 2)
            end = length if end < 0 else end + 2
            line += source.count("\n", at, end)
            at = end
        elif char == '"':
            text = []
            made = False
            end = at + 1
            while True:
                if end >= length:
                    raise Problem(f"{where}:{line}: a string does not end")
                char = source[end]
                if char == '"':
                    break
                if char != "\\":
                    text.append(char)
                    end += 1
                    continue
                escape = source[end + 1]
                end += 2
                if escape == "{":
                    made = True
                    depth = 1
                    while depth and end < length:
                        if source[end] == '"':
                            end += 1
                            while source[end] != '"':
                                end += 2 if source[end] == "\\" else 1
                        elif source[end] == "{":
                            depth += 1
                        elif source[end] == "}":
                            depth -= 1
                        end += 1
                elif escape == "u":
                    close = source.index("}", end)
                    text.append(chr(int(source[end + 1 : close], 16)))
                    end = close + 1
                else:
                    text.append({"n": "\n"}.get(escape, escape))
            yield ("made" if made else "text"), "".join(text), line
            line += source.count("\n", at, end)
            at = end + 1
        elif source.startswith("@tr", at) and not source[at + 3 : at + 4].isalnum():
            yield "word", "@tr", line
            at += 3
        elif source.startswith("=>", at):
            yield "sign", "=>", line
            at += 2
        elif char.isalpha() or char == "_":
            end = at + 1
            while end < length and (source[end].isalnum() or source[end] in "_-"):
                end += 1
            yield "word", source[at:end], line
            at = end
        else:
            yield "sign", char, line
            at += 1


def read_slint(where, source, texts):
    tokens = list(slint_tokens(source, where))
    notes = {line: value for kind, value, line in tokens if kind == "note"}
    tokens = [token for token in tokens if token[0] != "note"]
    for index, (kind, word, line) in enumerate(tokens):
        if (kind, word) != ("word", "@tr"):
            continue
        place = f"{where}:{line}"
        rest = tokens[index + 1 : index + 8] + [("end", "", 0)] * 7
        if rest[0][:2] != ("sign", "(") or rest[1][0] != "text":
            raise Problem(f"{place}: @tr(...) takes a text, written out in full")
        context = ""
        text = rest[1][1]
        rest = rest[2:]
        if rest[0][:2] == ("sign", "=>"):
            if rest[1][0] != "text":
                raise Problem(f"{place}: a text must follow the context of @tr(...)")
            context, text = text, rest[1][1]
            rest = rest[2:]
        many = None
        if rest[0][:2] == ("sign", "|"):
            if rest[1][0] != "text" or rest[2][:2] != ("sign", "%"):
                raise Problem(
                    f'{place}: a text that depends on a count is written @tr("one" | "many" % count)'
                )
            many = rest[1][1]
        texts.add(place, context, text, many, notes_above(notes, line))


def read_script(where, source, texts):
    notes = {}
    for line, row in enumerate(source.split("\n"), 1):
        found = SCRIPT_NOTE.match(row)
        if found:
            notes[line] = found.group(1)
    reader = json.JSONDecoder()
    for call in SCRIPT_CALL.finditer(source):
        at = call.end()
        read = []
        for _ in range(2 if call.group(1) == "trc" else 1):
            while at < len(source) and source[at] in ", \n":
                at += 1
            try:
                text, at = reader.raw_decode(source, at)
            except json.JSONDecodeError:
                break
            if not isinstance(text, str):
                break
            read.append(text)
        else:
            line = source.count("\n", 0, call.start()) + 1
            context = read[0] if len(read) == 2 else ""
            texts.add(f"{where}:{line}", context, read[-1], None, notes_above(notes, line))


def collect():
    texts = Texts()
    read_script(SCRIPT, (ROOT / SCRIPT).read_text("utf-8"), texts)
    collector = ROOT / "collect_devices/source"
    windows = (ROOT / "crates/coldplate-ui/ui").glob("*.slint")
    for path in sorted([*windows, *collector.glob("*.slint")]):
        read_slint(path.relative_to(ROOT).as_posix(), path.read_text("utf-8"), texts)
    read = {}
    tests = set()
    sources = (ROOT / "crates").glob("*/src/**/*.rs")
    for path in sorted([*sources, *collector.glob("*.rs"), *collector.glob("*/*.rs")]):
        where = path.relative_to(ROOT).as_posix()
        read[path], modules = without_tests(list(rust_tokens(path.read_text("utf-8"), where)))
        own = path.name in ("lib.rs", "main.rs", "mod.rs")
        folder = path.parent if own else path.with_suffix("")
        for module in modules:
            tests.add(folder / f"{module}.rs")
            tests.add(folder / module)
    for path, tokens in read.items():
        if not tests.intersection([path, *path.parents]):
            read_rust(path.relative_to(ROOT).as_posix(), tokens, texts)
    return texts.found


def quote(text):
    escapes = {"\\": "\\\\", '"': '\\"', "\n": "\\n", "\t": "\\t", "\r": "\\r"}
    return '"' + "".join(escapes.get(char, char) for char in text) + '"'


def unquote(quoted, where):
    quoted = quoted.strip()
    if len(quoted) < 2 or quoted[0] != '"' or quoted[-1] != '"':
        raise Problem(f"{where}: expected a text in quotes, found {quoted!r}")
    data = bytearray()
    inner = quoted[1:-1]
    at = 0
    while at < len(inner):
        char = inner[at]
        at += 1
        if char != "\\" or at >= len(inner):
            data += char.encode("utf-8")
            continue
        escape = inner[at]
        at += 1
        plain = {"n": 10, "t": 9, "r": 13, "a": 7, "b": 8, "v": 11, "f": 12}
        if escape in plain:
            data.append(plain[escape])
        elif escape == "x":
            digits = re.match(r"[0-9a-fA-F]*", inner[at:]).group(0)
            data.append(int(digits or "0", 16) & 0xFF)
            at += len(digits)
        elif escape in "01234567":
            digits = re.match(r"[0-7]{0,2}", inner[at:]).group(0)
            data.append(int(escape + digits, 8) & 0xFF)
            at += len(digits)
        else:
            data += escape.encode("utf-8")
    return data.decode("utf-8", "replace")


def write_text(lines, keyword, text):
    parts = text.split("\n")
    pieces = [part + "\n" for part in parts[:-1]] + ([parts[-1]] if parts[-1] else [])
    if len(pieces) <= 1:
        lines.append(f"{keyword} {quote(text)}")
    else:
        lines.append(f'{keyword} ""')
        lines.extend(quote(piece) for piece in pieces)


class Catalogue:
    def __init__(self):
        self.preamble = []
        self.header = []
        self.entries = {}

    @classmethod
    def read(cls, where, text):
        catalogue = cls()
        entry = None
        part = None

        def new_entry():
            return {"context": "", "id": None, "many": None, "forms": {}, "flags": [],
                    "said": [], "previous": []}

        def keep(entry):
            if entry is None or entry["id"] is None:
                return
            if entry["id"] == "" and not entry["context"]:
                catalogue.preamble = entry["said"]
                for line in entry["forms"].get(0, "").split("\n"):
                    if ":" in line:
                        name, value = line.split(":", 1)
                        catalogue.header.append((name.strip(), value.strip()))
                return
            catalogue.entries[(entry["context"], entry["id"])] = entry

        for number, line in enumerate(text.split("\n"), 1):
            line = line.strip()
            place = f"{where}:{number}"
            if not line:
                if entry is not None and entry["id"] is not None:
                    keep(entry)
                    entry = None
                part = None
                continue
            if line.startswith("#"):
                if entry is not None and entry["forms"]:
                    keep(entry)
                    entry, part = None, None
                entry = entry or new_entry()
                if line.startswith("#,"):
                    entry["flags"] += [flag.strip() for flag in line[2:].split(",") if flag.strip()]
                elif line.startswith("#|"):
                    entry["previous"].append(line)
                elif line == "#" or line.startswith("# "):
                    entry["said"].append(line)
                continue
            if line.startswith('"'):
                if entry is None or part is None:
                    raise Problem(f"{place}: a text without an entry to belong to")
                text = unquote(line, place)
            else:
                keyword, _, quoted = line.partition(" ")
                if keyword in ("msgctxt", "msgid") and entry is not None and entry["id"] is not None:
                    keep(entry)
                    entry = None
                entry = entry or new_entry()
                form = re.fullmatch(r"msgstr\[(\d+)\]", keyword)
                if keyword == "msgctxt":
                    part = "context"
                elif keyword == "msgid":
                    part = "id"
                    entry["id"] = ""
                elif keyword == "msgid_plural":
                    part = "many"
                    entry["many"] = ""
                elif keyword == "msgstr":
                    part = 0
                elif form:
                    part = int(form.group(1))
                else:
                    raise Problem(f"{place}: {keyword!r} is not part of a catalogue")
                if isinstance(part, int):
                    entry["forms"].setdefault(part, "")
                text = unquote(quoted, place)
            if isinstance(part, int):
                entry["forms"][part] += text
            else:
                entry[part] += text
        keep(entry)
        return catalogue

    def field(self, name):
        return next((value for key, value in self.header if key == name), None)

    def set_default(self, name, value):
        if self.field(name) is None:
            self.header.append((name, value))

    def forms(self):
        match = re.search(r"nplurals\s*=\s*(\d+)", self.field("Plural-Forms") or "")
        return max(1, int(match.group(1))) if match else 2


def guess(text, source, gone):
    best, near = NEAR_ENOUGH, None
    for entry in gone:
        if (entry["many"] is None) != (source["many"] is None):
            continue
        matcher = difflib.SequenceMatcher(None, entry["id"], text, autojunk=False)
        if matcher.real_quick_ratio() <= best or matcher.quick_ratio() <= best:
            continue
        score = matcher.ratio()
        if score > best:
            best, near = score, entry
    if near is None:
        return None
    was = []
    if near["context"]:
        write_text(was, "msgctxt", near["context"])
    write_text(was, "msgid", near["id"])
    if near["many"] is not None:
        write_text(was, "msgid_plural", near["many"])
    flags = near["flags"] + ([] if "fuzzy" in near["flags"] else ["fuzzy"])
    return {**near, "flags": flags, "previous": [f"#| {line}" for line in was]}


def render(found, catalogue, template):
    lines = list(catalogue.preamble)
    lines.append('msgid ""')
    lines.append('msgstr ""')
    lines.extend(quote(f"{name}: {value}\n") for name, value in catalogue.header)
    count = catalogue.forms()
    gone = [
        entry
        for key, entry in catalogue.entries.items()
        if key not in found and any(entry["forms"].values())
    ]
    for (context, text), source in sorted(found.items(), key=lambda item: (item[0][1], item[0][0])):
        old = catalogue.entries.get((context, text))
        if old is not None and (old["many"] is None) != (source["many"] is None):
            old = None
        if old is None:
            old = guess(text, source, gone)
        lines.append("")
        if old is not None:
            lines.extend(old["said"])
        lines.extend(f"#. {note}" for note in source["notes"])
        lines.extend(f"#: {file}" for file in sorted(source["files"]))
        if old is not None and old["flags"]:
            lines.append("#, " + ", ".join(old["flags"]))
        if old is not None and "fuzzy" in old["flags"]:
            lines.extend(old["previous"])
        if context:
            write_text(lines, "msgctxt", context)
        write_text(lines, "msgid", text)
        if source["many"] is None:
            write_text(lines, "msgstr", old["forms"].get(0, "") if old else "")
        else:
            write_text(lines, "msgid_plural", source["many"])
            forms = old["forms"] if old else {}
            for form in range(2 if template else max(count, len(forms))):
                write_text(lines, f"msgstr[{form}]", forms.get(form, ""))
    return "\n".join(lines) + "\n"


def template_catalogue():
    catalogue = Catalogue()
    catalogue.preamble = [
        "# The texts Coldplate shows, to be translated.",
        "#",
        "# Written by tools/extract-texts.py; changes made here are lost. A language",
        f"# has its own file, lang/<code>/LC_MESSAGES/{DOMAIN}.po. See docs/07_translating.md.",
        "#",
    ]
    catalogue.header = [
        ("Project-Id-Version", "coldplate"),
        ("MIME-Version", "1.0"),
        ("Content-Type", "text/plain; charset=UTF-8"),
        ("Content-Transfer-Encoding", "8bit"),
        ("Plural-Forms", TWO_FORMS),
    ]
    return catalogue


def catalogue_files():
    return sorted(LANG.glob(f"*/LC_MESSAGES/{DOMAIN}.po"))


def language_list():
    return "".join(f"{path.parent.parent.name}\n" for path in catalogue_files())


def translated(found, catalogue):
    done = 0
    for key, source in found.items():
        old = catalogue.entries.get(key)
        if old and "fuzzy" not in old["flags"] and (old["many"] is None) == (source["many"] is None):
            done += any(old["forms"].values())
    return done


def places(text):
    return Counter(PLACE.findall(text))


def edges(text):
    return text[: len(text) - len(text.lstrip())], text[len(text.rstrip()):]


def end(text):
    text = text.rstrip()
    return "\u2026" if text.endswith("...") else ENDS.get(text[-1:], "")


def lint(code, catalogue, found):
    problems = []
    for (context, text), entry in sorted(catalogue.entries.items()):
        if "fuzzy" in entry["flags"] or not any(entry["forms"].values()):
            continue
        sources = [text] if entry["many"] is None else [text, entry["many"]]
        notes = " ".join(found.get((context, text), {}).get("notes", []))
        offered = set(places(notes)) - set(places(text))
        wrong = set()
        if entry["many"] is not None and set(entry["forms"]) != set(range(catalogue.forms())):
            wrong.add("not one translation for each plural form")
        for said in entry["forms"].values():
            if not said:
                wrong.add("a plural form without a translation")
                continue
            if offered and set(places(said)) <= set(places(text)) | offered:
                pass
            elif all(places(source) != places(said) for source in sources):
                wrong.add("other places in braces than the English")
            for name, of in (
                ("line breaks", lambda text: text.count("\n")),
                ("spaces at its ends", edges),
            ):
                if all(of(source) != of(said) for source in sources):
                    wrong.add(f"other {name} than the English")
            if not any(end(said) == end(source) or (end(source), end(said)) == ("", ".") for source in sources):
                wrong.add("other punctuation at its end than the English")
        named = f"{text!r} ({context})" if context else repr(text)
        problems += [f"{code}: {named}: {what}" for what in sorted(wrong)]
    return problems


def width(text):
    return sum(2 if unicodedata.east_asian_width(char) in "WF" else 1 for char in text)


def long_texts(code, catalogue):
    found = []
    for (_, text), entry in sorted(catalogue.entries.items()):
        if "fuzzy" in entry["flags"] or "\n" in text:
            continue
        room = max(width(source) for source in (text, entry["many"] or ""))
        for said in entry["forms"].values():
            if width(said) > max(room * 1.5, room + SHORT_ROOM):
                found.append(f"{code}: {text!r}: {said!r}")
    return found


def new_language(code, name):
    if not re.fullmatch(r"[a-z]{2,3}(_[A-Z]{2})?(@[a-z]+)?", code):
        raise Problem(
            f"{code!r} does not look like the code of a language: de, pt_BR, sr@latin"
        )
    path = LANG / code / "LC_MESSAGES" / f"{DOMAIN}.po"
    if path.exists():
        raise Problem(f"{path.relative_to(ROOT)} is there already")
    catalogue = Catalogue()
    catalogue.preamble = [
        f"# Coldplate in {name}.",
        "#",
        "# Translations go into the msgstr lines. Corrections are welcome; see",
        "# docs/07_translating.md.",
        "#",
    ]
    forms = PLURAL_FORMS.get(code.split("_")[0].split("@")[0], TWO_FORMS)
    catalogue.header = [
        ("Project-Id-Version", "coldplate"),
        ("MIME-Version", "1.0"),
        ("Content-Type", "text/plain; charset=UTF-8"),
        ("Content-Transfer-Encoding", "8bit"),
        ("Language", code),
        ("X-Language-Name", name),
        ("Plural-Forms", forms),
    ]
    path.parent.mkdir(parents=True)
    path.write_text(render(collect(), catalogue, False), "utf-8")
    LANGUAGES.write_text(language_list(), "utf-8")
    print(f"wrote {path.relative_to(ROOT)} and {LANGUAGES.relative_to(ROOT)}")
    print(
        f"Plural-Forms in its header is {forms!r}; "
        "put the rule of this language there if it differs."
    )


RUST_SAMPLE = r"""
//! In a comment: tr("not this")
/* and /* nested */ tr("nor this") */
fn tr(text: &str) -> String { text.to_owned() }
fn sample<'a>(name: &'a str) {
    let signs = ['"', '\'', '{'];
    let plain = tr("Plain \"quoted\" \u{201c}text\u{201d}\n");
    // i18n: {0} is a fan
    // i18n: second line
    let split = trf(
        "Split over \
         two lines: {0}",
        &[&1],
    );
    let raw = i18n::tr(r#"raw "text" \n"#);
    let counted = trn("{n} value", "{n} values", 3, &[]);
    let told_apart = trc("fan", "Off");
    let told_apart_too = trc_static("pump", "Off");
    const TABLE: &[&str] = &[tr_later("Later"), tr_later("Later too")];
    let fixed = tr_static("Static");
    let worked_out = tr(name);
    let other = name.tr("a method of something else");
    let bytes = b"tr(\"bytes\")";
    format!("tr(\"inside a string\")");
}
#[cfg(test)]
mod tests {
    fn test() { tr("In a test"); let brace = '}'; }
}
#[cfg(test)]
mod more_tests;
fn after() { tr("After the tests"); }
"""

SLINT_SAMPLE = r"""
// In a comment: @tr("not this")
export component Sample {
    // i18n: shown when nothing is picked
    Text { text: @tr("Pick a value"); }
    Text { text: @tr("fan" => "Off"); }
    Text { text: @tr("{n} fan" | "{n} fans" % count); }
    Text { text: @tr("Value: {}", "\{root.x + "}"}"); }
    Text { text: "plain \{a} \u{201c}"; }
    Text { text: @tr("Line\nbreak \"quoted\""); }
}
"""

SCRIPT_SAMPLE = r"""
const tr = (text) => texts[text] || text;
function sample(name) {
  // i18n: a button
  const open = trc("web page", "Open");
  const told = trf(
    "Fan {0}: \u22122 \"quoted\"", name);
  return [tr("Plain"), tr(name), tr('single'), other.tr("a method"), str("not a call")];
}
"""

PO_SAMPLE = r"""# Kept: what stands above the header.

msgid ""
msgstr ""
"Language: xx\n"
"Plural-Forms: nplurals=3; plural=(n==1 ? 0 : n<5 ? 1 : 2);\n"

# Kept: what a translator noted.
#. Dropped: written anew from the source.
#: some/old/place.rs
#, fuzzy
msgid "Pick a value"
msgstr "Wert wählen"
msgctxt "fan"
msgid "Off"
msgstr ""
"Steht \"still\"\n"
"und \303\244ndert nichts"

msgid "No longer used"
msgstr "Weg"

# Kept: goes with the new wording.
msgid "Values: {}"
msgstr "Werte: {}"

msgid "{n} fan"
msgid_plural "{n} fans"
msgstr[0] "eins"
msgstr[1] "wenige"

#~ msgid "Obsolete"
#~ msgstr "Veraltet"
"""


def self_test():
    texts = Texts()
    tokens, modules = without_tests(list(rust_tokens(RUST_SAMPLE, "sample.rs")))
    read_rust("sample.rs", tokens, texts)
    assert modules == ["more_tests"], modules
    found = {key: (entry["many"], entry["notes"]) for key, entry in texts.found.items()}
    assert found == {
        ("", 'Plain "quoted" \u201ctext\u201d\n'): (None, []),
        ("", "Split over two lines: {0}"): (None, ["{0} is a fan", "second line"]),
        ("", 'raw "text" \\n'): (None, []),
        ("", "{n} value"): ("{n} values", []),
        ("fan", "Off"): (None, []),
        ("pump", "Off"): (None, []),
        ("", "Later"): (None, []),
        ("", "Later too"): (None, []),
        ("", "Static"): (None, []),
        ("", "After the tests"): (None, []),
    }, found

    texts = Texts()
    read_slint("sample.slint", SLINT_SAMPLE, texts)
    found = {key: (entry["many"], entry["notes"]) for key, entry in texts.found.items()}
    assert found == {
        ("", "Pick a value"): (None, ["shown when nothing is picked"]),
        ("fan", "Off"): (None, []),
        ("", "{n} fan"): ("{n} fans", []),
        ("", "Value: {}"): (None, []),
        ("", 'Line\nbreak "quoted"'): (None, []),
    }, found

    script = Texts()
    read_script("sample.js", SCRIPT_SAMPLE, script)
    found = {key: (entry["many"], entry["notes"]) for key, entry in script.found.items()}
    assert found == {
        ("web page", "Open"): (None, ["a button"]),
        ("", 'Fan {0}: \u22122 "quoted"'): (None, []),
        ("", "Plain"): (None, []),
    }, found

    catalogue = Catalogue.read("sample.po", PO_SAMPLE)
    assert catalogue.forms() == 3
    assert catalogue.entries[("fan", "Off")]["forms"][0] == 'Steht "still"\nund ändert nichts'
    written = render(texts.found, catalogue, False)
    for kept in (
        "# Kept: what stands above the header.\nmsgid \"\"",
        '# Kept: what a translator noted.\n#. shown when nothing is picked\n#: sample.slint\n#, fuzzy\nmsgid "Pick a value"\nmsgstr "Wert wählen"',
        'msgctxt "fan"\nmsgid "Off"\nmsgstr ""\n"Steht \\"still\\"\\n"\n"und ändert nichts"',
        'msgid_plural "{n} fans"\nmsgstr[0] "eins"\nmsgstr[1] "wenige"\nmsgstr[2] ""',
        '# Kept: goes with the new wording.\n#: sample.slint\n#, fuzzy\n#| msgid "Values: {}"\nmsgid "Value: {}"\nmsgstr "Werte: {}"',
    ):
        assert kept in written, f"{kept}\n---\n{written}"
    for gone in ("No longer used", "Obsolete", "Dropped", "some/old/place.rs"):
        assert gone not in written, gone
    again = render(texts.found, Catalogue.read("sample.po", written), False)
    assert again == written, again
    assert translated(texts.found, Catalogue.read("sample.po", written)) == 2
    changed = written.replace("#, fuzzy\n#| msgid", "#| msgid")
    changed = changed.replace("eins", "{n}").replace('"Werte: {}"', '"Werte: {}!"')
    checked = Catalogue.read("sample.po", changed)
    assert lint("xx", checked, texts.found) == [
        "xx: 'Value: {}': other punctuation at its end than the English",
        "xx: '{n} fan': a plural form without a translation",
        "xx: '{n} fan': other places in braces than the English",
        "xx: 'Off' (fan): other line breaks than the English",
    ], lint("xx", checked, texts.found)
    assert long_texts("xx", checked) == ["xx: 'Off': 'Steht \"still\"\\nund ändert nichts'"]
    print("the readers cope with their samples")


def main():
    parser = argparse.ArgumentParser(
        description="Collects the texts Coldplate shows and keeps the catalogues in step.",
        epilog=(
            "Reads every @tr(...) in crates/coldplate-ui/ui/*.slint and every call of tr, trf, trn, trc, "
            "tr_static, trc_static and tr_later with the text written out as its first argument in "
            "crates/*/src/**/*.rs. Also reads Slint and Rust files in collect_devices/source. "
            "Tests are left out. The web page's script is read for tr, trf and trc "
            "with a text in double quotes. Writes the template and lang/LINGUAS, the list of languages; "
            "with --sync also the catalogues, where a "
            "reworded text keeps its old translation as a guess. docs/07_translating.md has the rest."
        ),
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="change nothing; exit with 1 if the template, lang/LINGUAS, or with --sync a catalogue, "
        "is out of date",
    )
    parser.add_argument(
        "--sync",
        action="store_true",
        help="bring every catalogue in step with the template, as the translation pass does",
    )
    parser.add_argument(
        "--lint",
        action="store_true",
        help="exit with 1 if a translation differs from its English in places, line breaks, "
        "spaces at its ends or punctuation at its end",
    )
    parser.add_argument(
        "--complete",
        action="append",
        default=[],
        metavar="CODE",
        help="exit with 1 if this language, or with 'all' any language, has a text without "
        "a translation; may be given more than once",
    )
    parser.add_argument(
        "--long",
        action="append",
        default=[],
        metavar="CODE",
        help="list this language's one-line translations more than half as wide again as "
        "the English, to look at in a picture; 'all' for every language",
    )
    parser.add_argument(
        "--new",
        nargs=2,
        metavar=("CODE", "NAME"),
        help="start a catalogue: the language's code and what the language calls itself",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="try this tool's readers on built-in samples and exit",
    )
    arguments = parser.parse_args()
    if arguments.self_test:
        self_test()
        return 0
    try:
        if arguments.new:
            new_language(*arguments.new)
            return 0
        found = collect()
        wanted = {
            TEMPLATE: render(found, template_catalogue(), True),
            LANGUAGES: language_list(),
        }
        report = []
        missing = []
        problems = []
        long = []
        codes = set()
        for path in catalogue_files():
            catalogue = Catalogue.read(path.relative_to(ROOT).as_posix(), path.read_text("utf-8"))
            code = path.parent.parent.name
            if arguments.sync:
                catalogue.set_default("Content-Type", "text/plain; charset=UTF-8")
                catalogue.set_default("Language", code)
                catalogue.set_default("X-Language-Name", code)
                wanted[path] = render(found, catalogue, False)
                catalogue = Catalogue.read(path.relative_to(ROOT).as_posix(), wanted[path])
            done = translated(found, catalogue)
            guesses = sum("fuzzy" in entry["flags"] for entry in catalogue.entries.values())
            report.append(
                f"{code}: {done} of {len(found)} texts translated"
                + (f", {guesses} guessed from an older wording" if guesses else "")
            )
            codes.add(code)
            left = len(found) - done
            if left and {code, "all"} & set(arguments.complete):
                missing.append(f"{code}: {left} {'text' if left == 1 else 'texts'} without a translation")
            if arguments.lint:
                problems += lint(code, catalogue, found)
            if {code, "all"} & set(arguments.long):
                long += long_texts(code, catalogue)
        unknown = (set(arguments.complete) | set(arguments.long)) - codes - {"all"}
        missing += [f"{code}: there is no catalogue" for code in sorted(unknown)]
    except Problem as problem:
        print(f"extract-texts: {problem}", file=sys.stderr)
        return 2
    stale = [
        path
        for path, text in wanted.items()
        if not path.exists() or path.read_text("utf-8") != text
    ]
    for line in long:
        print(line)
    for line in problems + missing:
        print(line, file=sys.stderr)
    if arguments.check:
        for path in stale:
            print(f"out of date: {path.relative_to(ROOT)}", file=sys.stderr)
        if stale:
            again = "tools/extract-texts.py --sync" if arguments.sync else "tools/extract-texts.py"
            print(f"run {again} and commit what it changes", file=sys.stderr)
        return 1 if stale or missing or problems else 0
    for path in stale:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(wanted[path], "utf-8")
        print(f"wrote {path.relative_to(ROOT)}")
    print(f"{len(found)} texts")
    for line in report:
        print(line)
    return 1 if missing or problems else 0


if __name__ == "__main__":
    sys.exit(main())
