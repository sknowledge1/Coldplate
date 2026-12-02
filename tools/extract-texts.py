#!/usr/bin/env python3
"""Collects the texts Coldplate shows and keeps the catalogues in step.

    tools/extract-texts.py                    write lang/coldplate-ui.pot and bring
                                              every catalogue up to date
    tools/extract-texts.py --check            change nothing; fail if that would
                                              change a file
    tools/extract-texts.py --new fr Français  start a catalogue for a language
    tools/extract-texts.py --check --complete de
                                              also fail if a text has no
                                              German translation

Read are every @tr(...) in crates/coldplate-ui/ui/*.slint and every call of
tr, trf, trn, trc, tr_static, trc_static and tr_later with the text
written out as its first argument in crates/*/src/**/*.rs. Tests are left out.

The template lists every text once, sorted, with the files that use it. A
catalogue (lang/<code>/LC_MESSAGES/coldplate-ui.po) gets the texts that are
new, with an empty translation, loses the ones no longer used and keeps
every translation it has. docs/translating.md says how texts are marked.

Needs Python 3 and nothing else.
"""

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LANG = ROOT / "lang"
DOMAIN = "coldplate-ui"
TEMPLATE = LANG / f"{DOMAIN}.pot"

# The functions that take a text, and how many texts each takes.
PLAIN = {"tr", "trf", "tr_static", "tr_later"}
COUNTED = "trn"
WITH_CONTEXT = {"trc", "trc_static"}

# A comment that starts like this, on the lines right above a text, is
# passed on to the translators.
NOTE = "i18n:"

TWO_FORMS = "nplurals=2; plural=(n != 1);"


class Problem(Exception):
    """Something in the sources or in a catalogue this tool cannot work with."""


# ------------------------------------------------------------------ sources


def rust_string(source, start, where):
    """Reads the string that opens at source[start]; returns it and its end."""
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
            # A backslash at the end of a line: the text goes on at the
            # next thing written.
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
    """The words, signs, strings and notes of a Rust file, each with its line.

    Yields (kind, value, line); kind is "word", "sign", "text" or "note".
    """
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
                # The name of a lifetime.
                at += 1
        elif char.isalpha() or char == "_":
            end = at + 1
            while end < length and (source[end].isalnum() or source[end] == "_"):
                end += 1
            word = source[at:end]
            raw = re.match(r'(#*)"', source[end:]) if word in ("r", "br", "cr") else None
            if raw:
                # A raw string: what is written is what is meant.
                closing = '"' + raw.group(1)
                begin = end + len(raw.group(0))
                finish = source.find(closing, begin)
                if finish < 0:
                    raise Problem(f"{where}:{line}: a raw string does not end")
                yield "text", source[begin:finish], line
                line += source.count("\n", at, finish)
                at = finish + len(closing)
            elif word in ("b", "c") and source.startswith('"', end):
                # Bytes, or a string for C: never a text to translate.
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
    """Drops the modules that are only built for tests, `#[cfg(test)] mod ...`;
    returns the rest, and the names of such modules that are kept in files
    of their own."""
    kept = []
    modules = []
    marker = [("sign", "#"), ("sign", "["), ("word", "cfg"), ("sign", "("),
              ("word", "test"), ("sign", ")"), ("sign", "]"), ("word", "mod")]  # fmt: skip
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
        # The module is written out here: it goes, up to where it closes.
        depth = 1
        while at < len(tokens) and depth:
            if tokens[at][:2] == ("sign", "{"):
                depth += 1
            elif tokens[at][:2] == ("sign", "}"):
                depth -= 1
            at += 1
    return kept, modules


def notes_above(notes, line):
    """The notes on the lines right above `line`, in the order written."""
    found = []
    line -= 1
    while line in notes:
        found.insert(0, notes[line])
        line -= 1
    return found


class Texts:
    """Every text found, by its context and its English wording."""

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
            # A text that is worked out: its wordings are marked elsewhere.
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
    """The same for a .slint file. A string with something worked out inside
    it (`\\{...}`) comes as kind "made"."""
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
                    # Something worked out inside the string, which may
                    # hold braces and strings of its own.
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


def collect():
    texts = Texts()
    for path in sorted((ROOT / "crates/coldplate-ui/ui").glob("*.slint")):
        read_slint(path.relative_to(ROOT).as_posix(), path.read_text("utf-8"), texts)
    # A module of tests in a file of its own is marked as one where it is
    # declared, so every file is looked through before any text is taken.
    read = {}
    tests = set()
    for path in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
        where = path.relative_to(ROOT).as_posix()
        read[path], modules = without_tests(list(rust_tokens(path.read_text("utf-8"), where)))
        for module in modules:
            tests.add(path.parent / f"{module}.rs")
            tests.add(path.parent / module / "mod.rs")
    for path, tokens in read.items():
        if path not in tests:
            read_rust(path.relative_to(ROOT).as_posix(), tokens, texts)
    return texts.found


# --------------------------------------------------------------- catalogues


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
    """One text of an entry; a text of several lines is written line by line."""
    parts = text.split("\n")
    pieces = [part + "\n" for part in parts[:-1]] + ([parts[-1]] if parts[-1] else [])
    if len(pieces) <= 1:
        lines.append(f"{keyword} {quote(text)}")
    else:
        lines.append(f'{keyword} ""')
        lines.extend(quote(piece) for piece in pieces)


class Catalogue:
    """What a .po file holds that the next version of it keeps."""

    def __init__(self):
        # Comment lines above the header, the header's fields in their
        # order, and for each text its translations and what was noted.
        self.preamble = []
        self.header = []
        self.entries = {}

    @classmethod
    def read(cls, where, text):
        catalogue = cls()
        entry = None
        part = None

        def new_entry():
            return {"context": "", "id": None, "many": None, "forms": {}, "flags": [], "said": []}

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
                # Comments with an empty line after them belong to the
                # entry that follows.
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
                elif line == "#" or line.startswith("# "):
                    # What a translator wrote down for the next one.
                    entry["said"].append(line)
                # References, notes from the source and entries no longer
                # used are written anew or dropped.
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
        """How many forms a text that depends on a count has in this language."""
        match = re.search(r"nplurals\s*=\s*(\d+)", self.field("Plural-Forms") or "")
        return max(1, int(match.group(1))) if match else 2


def render(found, catalogue, template):
    """The file for a catalogue holding the texts found, or the template."""
    lines = list(catalogue.preamble)
    lines.append('msgid ""')
    lines.append('msgstr ""')
    lines.extend(quote(f"{name}: {value}\n") for name, value in catalogue.header)
    count = catalogue.forms()
    for (context, text), source in sorted(found.items(), key=lambda item: (item[0][1], item[0][0])):
        old = catalogue.entries.get((context, text))
        # A translation made for a text without a count says nothing about
        # the same text with one, and the other way round.
        if old is not None and (old["many"] is None) != (source["many"] is None):
            old = None
        lines.append("")
        if old is not None:
            lines.extend(old["said"])
        lines.extend(f"#. {note}" for note in source["notes"])
        lines.extend(f"#: {file}" for file in sorted(source["files"]))
        if old is not None and old["flags"]:
            lines.append("#, " + ", ".join(old["flags"]))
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
        f"# has its own file, lang/<code>/LC_MESSAGES/{DOMAIN}.po. See docs/translating.md.",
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


def translated(found, catalogue):
    done = 0
    for key, source in found.items():
        old = catalogue.entries.get(key)
        if old and "fuzzy" not in old["flags"] and (old["many"] is None) == (source["many"] is None):
            done += any(old["forms"].values())
    return done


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
        "# Translations go into the msgstr lines. tools/extract-texts.py keeps the",
        "# texts in step with the program; see docs/translating.md.",
        "#",
    ]
    catalogue.header = [
        ("Project-Id-Version", "coldplate"),
        ("MIME-Version", "1.0"),
        ("Content-Type", "text/plain; charset=UTF-8"),
        ("Content-Transfer-Encoding", "8bit"),
        ("Language", code),
        ("X-Language-Name", name),
        ("Plural-Forms", TWO_FORMS),
    ]
    path.parent.mkdir(parents=True)
    path.write_text(render(collect(), catalogue, False), "utf-8")
    print(f"wrote {path.relative_to(ROOT)}")
    print(
        "Plural-Forms in its header is the rule for English and German; "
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

msgid "{n} fan"
msgid_plural "{n} fans"
msgstr[0] "eins"
msgstr[1] "wenige"

#~ msgid "Obsolete"
#~ msgstr "Veraltet"
"""


def self_test():
    """Tries the readers on samples that hold what they must cope with."""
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

    # A catalogue keeps its translations, gains the new texts and loses
    # the ones no longer used; written twice it stays the same.
    catalogue = Catalogue.read("sample.po", PO_SAMPLE)
    assert catalogue.forms() == 3
    assert catalogue.entries[("fan", "Off")]["forms"][0] == 'Steht "still"\nund ändert nichts'
    written = render(texts.found, catalogue, False)
    for kept in (
        "# Kept: what stands above the header.\nmsgid \"\"",
        '# Kept: what a translator noted.\n#. shown when nothing is picked\n#: sample.slint\n#, fuzzy\nmsgid "Pick a value"\nmsgstr "Wert wählen"',
        'msgctxt "fan"\nmsgid "Off"\nmsgstr ""\n"Steht \\"still\\"\\n"\n"und ändert nichts"',
        'msgid_plural "{n} fans"\nmsgstr[0] "eins"\nmsgstr[1] "wenige"\nmsgstr[2] ""',
        'msgid "Value: {}"\nmsgstr ""',
    ):
        assert kept in written, f"{kept}\n---\n{written}"
    for gone in ("No longer used", "Obsolete", "Dropped", "some/old/place.rs"):
        assert gone not in written, gone
    again = render(texts.found, Catalogue.read("sample.po", written), False)
    assert again == written, again
    assert translated(texts.found, Catalogue.read("sample.po", written)) == 2
    print("the readers cope with their samples")


def main():
    parser = argparse.ArgumentParser(
        description="Collects the texts Coldplate shows and keeps the catalogues in step."
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="change nothing; exit with 1 if the template or a catalogue is out of date",
    )
    parser.add_argument(
        "--complete",
        action="append",
        default=[],
        metavar="CODE",
        help="exit with 1 if this language has a text without a translation; may be given more than once",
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
        wanted = {TEMPLATE: render(found, template_catalogue(), True)}
        report = []
        missing = []
        codes = set()
        for path in catalogue_files():
            catalogue = Catalogue.read(path.relative_to(ROOT).as_posix(), path.read_text("utf-8"))
            code = path.parent.parent.name
            catalogue.set_default("Content-Type", "text/plain; charset=UTF-8")
            catalogue.set_default("Language", code)
            catalogue.set_default("X-Language-Name", code)
            wanted[path] = render(found, catalogue, False)
            done = translated(found, catalogue)
            report.append(f"{code}: {done} of {len(found)} texts translated")
            codes.add(code)
            left = len(found) - done
            if code in arguments.complete and left:
                missing.append(f"{code}: {left} {'text' if left == 1 else 'texts'} without a translation")
        missing += [f"{code}: there is no catalogue" for code in arguments.complete if code not in codes]
    except Problem as problem:
        print(f"extract-texts: {problem}", file=sys.stderr)
        return 2
    stale = [
        path
        for path, text in wanted.items()
        if not path.exists() or path.read_text("utf-8") != text
    ]
    for line in missing:
        print(line, file=sys.stderr)
    if arguments.check:
        for path in stale:
            print(f"out of date: {path.relative_to(ROOT)}", file=sys.stderr)
        if stale:
            print("run tools/extract-texts.py and commit what it changes", file=sys.stderr)
        return 1 if stale or missing else 0
    for path in stale:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(wanted[path], "utf-8")
        print(f"wrote {path.relative_to(ROOT)}")
    print(f"{len(found)} texts")
    for line in report:
        print(line)
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
