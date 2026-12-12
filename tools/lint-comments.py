#!/usr/bin/env python3
"""Keeps comments to the bare minimum (CONTRIBUTING.md says which may stay).

    python3 tools/lint-comments.py [FILE ...]
    python3 tools/lint-comments.py --self-test

Without files it checks every Rust, Slint, Python, shell, TOML and YAML file git knows or would
add, and the packaging files with `#` comments. Prints each problem and exits with 1.
BUDGETS holds how many one-line comments of its own each file has; a file not listed has none.
It also refuses a test in crates/coldplate-ui, as cargo test builds none there.
"""

import argparse
import ast
import io
import re
import subprocess
import sys
import tokenize
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LONGEST = 100
SAFETY_LINES = 3
HEADER_LINES = 8
NOTICE_LINES = 6
BUDGETS = {
    ".github/workflows/ci.yml": 2,
    "about.toml": 1,
    "crates/coldplate-device/src/leakshield.rs": 1,
    "crates/coldplate-device/src/octo.rs": 1,
    "crates/coldplate-device/src/quadro.rs": 1,
    "crates/coldplate-engine/src/config.rs": 1,
    "crates/coldplate-engine/src/desktop.rs": 1,
    "crates/coldplate-engine/src/main.rs": 1,
    "crates/coldplate-engine/src/server.rs": 1,
    "crates/coldplate-engine/src/session.rs": 1,
    "crates/coldplate-engine/src/session/writes.rs": 1,
    "crates/coldplate-engine/src/tray.rs": 1,
    "crates/coldplate-engine/src/web.rs": 1,
    "crates/coldplate-proto/src/hid_descriptor.rs": 1,
    "crates/coldplate-proto/src/highflow/setting.rs": 1,
    "crates/coldplate-ui/Cargo.toml": 1,
    "crates/coldplate-ui/src/controller.rs": 1,
    "crates/coldplate-ui/src/controller/keys.rs": 3,
    "crates/coldplate-ui/src/controller/settings.rs": 1,
    "crates/coldplate-ui/src/demo.rs": 1,
    "crates/coldplate-ui/src/firmware.rs": 1,
    "crates/coldplate-ui/src/pages/page_import.rs": 2,
    "crates/coldplate-ui/src/placement.rs": 1,
    "crates/coldplate-ui/src/shortcuts.rs": 1,
    "crates/coldplate-ui/ui/elements.slint": 1,
    "crates/coldplate-ui/ui/fans-page.slint": 1,
    "crates/coldplate-ui/ui/overview-page.slint": 1,
    "crates/coldplate-ui/ui/widgets.slint": 2,
    "deny.toml": 1,
    "packaging/appimage/AppRun": 2,
    "packaging/appimage/Containerfile": 2,
    "packaging/flatpak/io.github.sknowledge1.Coldplate.yml": 10,
    "packaging/udev/70-coldplate.rules": 1,
    "tools/build-appimage.sh": 3,
    "tools/extract-texts.py": 1,
    "tools/smoke-test-package.sh": 1,
}

SLASHES = {".rs", ".slint"}
HASHES = {".sh", ".toml", ".yml", ".yaml", ".service", ".rules", ".desktop"}
HASH_NAMES = {"Containerfile", ".gitignore"}
WHOLE_LINES_ONLY = {".service", ".rules", ".desktop"}
YAML = {".yml", ".yaml"}
SHELL_KEYS = {"run", "script"}
EXTRACTED = re.compile(r"crates/[^/]+/src/.+\.rs|crates/coldplate-ui/ui/[^/]+\.slint")
COPYRIGHT = re.compile(r"(?:[Cc]opyright|©)\s*(?:\([cC]\)|©|\d{4}|[A-Z])")
LICENCE = re.compile(r"licen[cs]|SPDX|\b(?:GPL|LGPL|MIT|Apache|BSD|MPL|ISC)\b", re.I)
NOTE = "i18n:"
SAFETY = "SAFETY:"
MARKS = {
    ".rs": re.compile(r'(?<![\w.])(?:tr|trf|trn|trc|tr_static|trc_static|tr_later)\s*\(\s*(?:r#*)?"'),
    ".slint": re.compile(r'@tr\s*\(\s*"'),
}
TESTS = re.compile(r"#\[cfg\(test\)\]\s*mod\s+\w+\s*\{")
WINDOW = "crates/coldplate-ui/"
WINDOW_TEST = re.compile(r"#!?\[\s*(?:(?:\w+::)*test\s*[\](]|cfg(?:_attr)?\s*\([^\]]*\btest\b)")
CLAP = re.compile(r"\b(?:Parser|Subcommand|Args|ValueEnum)\b")
DERIVE = re.compile(r"\bderive\(([^)]*)\)")
ATTRIBUTE = re.compile(r"#!?\[")
ATTRIBUTE_ROW = re.compile(r"\s*#!?\[.*\]\s*")
DIRECTIVES = {
    "hashes": re.compile(r"shellcheck\s+[\w-]+=\S+(\s+#\s.{1,%d})?|(syntax|escape|check)=\S+" % LONGEST),
    "python": re.compile(
        r"fmt:\s*(skip|off|on)|noqa(:\s*[A-Z0-9, ]+)?|type:\s*ignore(\[[\w, -]+\])?|pylint:\s*(disable|enable)=\S+"
    ),
}
PINNED = re.compile(
    r"^\s*(-\s+)?uses:\s*[\"']?\S+@(sha256:[0-9a-f]{64}|[0-9a-f]{40})[\"']?\s+#\s*(v?\d[\w.\-]*|stable|beta|nightly)\s*$"
)
HEREDOC = re.compile(r"<<-?\s*\\?(['\"]?)([\w.\-]+)\1")
BLOCK_SCALAR = re.compile(r"^(\s*(?:-\s+)*)([\w.\-]+):\s*[|>][+-]?\d*\s*$")
YAML_VALUE = re.compile(r"^\s*(?:-\s+)*(?:[\w.\-]+:\s+)?")
HISTORY = "reads like history: say what is, not what was"
WORDING = [
    (re.compile(r"^(TODO|FIXME|XXX|HACK)\b|\b(TODO|FIXME|XXX|HACK):", re.I), "work to do belongs in an issue, not in a comment"),
    (re.compile(r"(?<!\bis)(?<!\bare)(?<!\bbe)(?<!\bbeen)(?<!\bwas)(?<!\bwere) used to\b"), f'"used to" {HISTORY}'),
    (re.compile(r"\bpreviously\b", re.I), f'"previously" {HISTORY}'),
    (re.compile(r"\bno longer\b(?! than)", re.I), f'"no longer" {HISTORY}'),
    (
        re.compile(r"^[\w.\-\[\]]+\s*=\s*\S+$|^[\w.:]+\(.*\)$|(=|\(|::).*[;{}]$"),
        "this reads as code that was commented out; delete it, or reword it",
    ),
]
ONE_LINE = "one line where the code would mislead, or none"


class Unreadable(Exception):
    pass


def kind_of(path):
    if path.suffix in SLASHES:
        return "slashes"
    if path.suffix == ".py":
        return "python"
    if path.suffix in HASHES or path.name in HASH_NAMES:
        return "hashes"
    if path.suffix:
        return None
    with path.open("rb") as file:
        first = file.readline(200).decode("utf-8", "replace")
    if re.match(r"#!.*\bpython", first):
        return "python"
    return "hashes" if re.match(r"#!.*\b(ba|da|z|k)?sh\b", first) else None


SLASH_TOKEN = re.compile(r"//[^\n]*|/\*|\"|'|\b[bc]?r(#*)\"")
STRING_REST = re.compile(r'(?:[^"\\]|\\.)*"', re.S)


def slint_string_end(source, at):
    while source[at] != '"':
        if source[at] != "\\":
            at += 1
        elif source[at + 1] != "{":
            at += 2
        else:
            depth = 1
            at += 2
            while depth:
                if source[at] == '"':
                    at = slint_string_end(source, at + 1)
                    continue
                depth += {"{": 1, "}": -1}.get(source[at], 0)
                at += 1
    return at + 1


def read_slashes(source, rust):
    code = list(source)
    comments = []

    def blank(start, end):
        for index in range(start, end):
            if code[index] != "\n":
                code[index] = " "

    at = 0
    while found := SLASH_TOKEN.search(source, at):
        start = found.start()
        token = found.group()
        line = source.count("\n", 0, start) + 1
        own = not source[source.rfind("\n", 0, start) + 1 : start].strip()
        try:
            if token.startswith("//"):
                at = found.end()
                blank(start, at)
                comments.append((line, own, token.rstrip()))
            elif token == "/*":
                depth = 1
                at = start + 2
                while depth and at < len(source):
                    if rust and source.startswith("/*", at):
                        depth += 1
                        at += 2
                    elif source.startswith("*/", at):
                        depth -= 1
                        at += 2
                    else:
                        at += 1
                blank(start, at)
                comments.append((line, own, None))
            elif token == '"':
                at = STRING_REST.match(source, start + 1).end() if rust else slint_string_end(source, start + 1)
                blank(start + 1, at - 1)
            elif token == "'":
                if not rust:
                    at = start + 1
                elif source.startswith("\\", start + 1):
                    at = source.index("'", start + 3) + 1
                    blank(start + 1, at - 1)
                elif source.startswith("'", start + 2):
                    at = start + 3
                    blank(start + 1, at - 1)
                else:
                    at = start + 1
            else:
                closing = '"' + found.group(1)
                at = source.index(closing, found.end()) + len(closing)
                blank(found.end(), at - len(closing))
        except (AttributeError, IndexError, ValueError):
            raise Unreadable(f"line {line}: a string does not end") from None
    return comments, "".join(code)


def closing_of(code, at, pair):
    depth = 1
    while depth and at < len(code):
        depth += {pair[0]: 1, pair[1]: -1}.get(code[at], 0)
        at += 1
    return at


def attributes_of(code):
    found = []
    for opened in ATTRIBUTE.finditer(code):
        if not found or opened.start() >= found[-1][1]:
            found.append((opened.start(), closing_of(code, opened.end(), "[]")))
    return found


def clap_lines(code, attributes):
    lines = set()
    for index, (start, end) in enumerate(attributes):
        derive = DERIVE.search(code, start, end)
        if not derive or not CLAP.search(derive.group(1)):
            continue
        first = last = index
        while first and not code[attributes[first - 1][1] : attributes[first][0]].strip():
            first -= 1
        while last + 1 < len(attributes) and not code[attributes[last][1] : attributes[last + 1][0]].strip():
            last += 1
        body = attributes[last][1]
        opening = code.find("{", body)
        ending = code.find(";", body)
        if opening >= 0 and not 0 <= ending < opening:
            ending = closing_of(code, opening + 1, "{}")
        lines.update(
            range(code.count("\n", 0, attributes[first][0]) + 1, code.count("\n", 0, max(ending, body)) + 2)
        )
    return lines


def blocks_of(comments, glue=()):
    rows = sorted([*((line, text) for line, text in comments), *((line, None) for line in glue)], key=lambda row: row[0])
    block = []
    for line, text in rows:
        if block and line != block[-1][0] + 1:
            yield [row for row in block if row[1] is not None]
            block = []
        block.append((line, text))
    yield [row for row in block if row[1] is not None]


def is_notice(block):
    text = " ".join(text for _, text in block)
    return (
        len(block) <= NOTICE_LINES
        and bool(COPYRIGHT.search(text) and LICENCE.search(text))
        and not any(row.startswith((NOTE, SAFETY)) for _, row in block)
    )


def check_wording(where, text):
    if not re.search(r"[^\W\d_]{2}", text):
        return [f"{where}: a comment without words; delete it"]
    return [f"{where}: {message}" for pattern, message in WORDING if pattern.search(text)]


def check_plain(name, lines):
    where = f"{name}:{lines[0][0]}"
    problems = []
    if len(lines) > 1:
        problems.append(f"{where}: {len(lines)} comment lines in a row; {ONE_LINE}")
    for line, text in lines:
        if len(text) > LONGEST:
            problems.append(f"{name}:{line}: a comment of {len(text)} characters; at most {LONGEST}")
        problems.extend(check_wording(f"{name}:{line}", text))
    return problems


def check_slashes(name, source, suffix):
    rust = suffix == ".rs"
    comments, code = read_slashes(source, rust)
    rows = code.split("\n")
    starts = [0]
    for row in rows:
        starts.append(starts[-1] + len(row) + 1)
    attributes = attributes_of(code) if rust else []
    clap = clap_lines(code, attributes)
    docs = {line for line, own, text in comments if text and text.startswith(("///", "//!"))}
    problems, own_lines, plain = [], [], []

    for start, end in attributes:
        line = code.count("\n", 0, start) + 1
        if re.match(r"#!?\[\s*doc\s*=", code[start:end]) and line not in clap:
            problems.append(f"{name}:{line}: a doc comment; only a command's help is written as `///`")
    for line, own, text in comments:
        if text is None:
            problems.append(f"{name}:{line}: a block comment; {ONE_LINE}")
        elif line in docs and not rust:
            problems.append(f"{name}:{line}: a comment starts with `//`, not `{text[:3]}`")
        elif line in docs:
            after = line + 1
            while after in docs:
                after += 1
            if not text.startswith("///") or text.startswith("////") or after not in clap:
                problems.append(f"{name}:{line}: a doc comment; only a command's help is written as `///`")
        elif not own:
            problems.append(f"{name}:{line}: a comment after code; a line of its own, or none")
        else:
            own_lines.append((line, text[2:].strip()))

    for found in WINDOW_TEST.finditer(code) if rust and name.startswith(WINDOW) else ():
        line = code.count("\n", 0, found.start()) + 1
        problems.append(
            f"{name}:{line}: a test in the window's crate, which cargo test never builds; move the "
            "code it tests to a crate without Slint, such as coldplate-engine, and the test with it"
        )

    marked = code
    for found in TESTS.finditer(code) if rust else ():
        end = closing_of(code, found.end(), "{}")
        marked = marked[: found.end()] + re.sub(r"[^\n]", " ", marked[found.end() : end]) + marked[end:]

    def taken(last):
        if not EXTRACTED.fullmatch(name):
            return False
        for found in MARKS[suffix].finditer(marked, starts[last]):
            if found.start() >= starts[last + 1]:
                break
            if not re.search(r"\.\s*$", marked[max(0, found.start() - 200) : found.start()]):
                return True
        return False

    unsafe_rows = {index for index, row in enumerate(rows) if rust and "unsafe" in re.findall(r"\w+", row)}

    def above_unsafe(last):
        while last < len(rows) and last not in unsafe_rows and ATTRIBUTE_ROW.fullmatch(rows[last]):
            last += 1
        first = rows[last] if last < len(rows) else ""
        carries = first.strip() and not first.rstrip().endswith((";", "{", "}", ","))
        return last in unsafe_rows or (bool(carries) and last + 1 in unsafe_rows)

    for block in blocks_of(own_lines):
        if not block or is_notice(block):
            continue
        last = block[-1][0]
        at = 0
        while at < len(block):
            line, text = block[at]
            end = at + 1
            if text.startswith(NOTE):
                while end < len(block) and block[end][1].startswith(NOTE):
                    end += 1
                if any(not note[len(NOTE) :].strip() for _, note in block[at:end]):
                    problems.append(f"{name}:{line}: an empty translator note")
                if end < len(block) or not taken(last):
                    problems.append(
                        f"{name}:{line}: a translator note no text takes; "
                        "it belongs on the line right above the one with tr( or @tr("
                    )
            else:
                while end < len(block) and not block[end][1].startswith((NOTE, SAFETY)):
                    end += 1
                if not text.startswith(SAFETY):
                    problems.extend(check_plain(name, block[at:end]))
                    plain.append(line)
                elif end < len(block) or not above_unsafe(last):
                    problems.append(
                        f"{name}:{line}: a SAFETY note not right above `unsafe`; it belongs on the line above "
                        "the code with `unsafe`, and no other comment takes the label"
                    )
                else:
                    if end - at > SAFETY_LINES:
                        problems.append(
                            f"{name}:{line}: a SAFETY note of {end - at} lines; at most {SAFETY_LINES}"
                        )
                    if text == SAFETY and end - at == 1:
                        problems.append(f"{name}:{line}: an empty SAFETY note")
            at = end
    return problems, plain


def trailing_comment(row, unquoted=False):
    if unquoted:
        found = re.search(r"\s#", row)
        return row[found.end() :].strip() if found and row[: found.start()].strip() else None
    quote = None
    braces = 0
    before = ""
    at = 0
    while at < len(row):
        char = row[at]
        if char == "\\" and quote != "'":
            before = "\\"
            at += 2
            continue
        if quote:
            quote = None if char == quote else quote
        elif char in "'\"":
            quote = char
        elif row.startswith("${", at):
            braces += 1
        elif char == "}" and braces:
            braces -= 1
        elif char == "#" and before.isspace() and not braces and row[:at].strip():
            return row[at + 1 :].strip()
        before = char
        at += 1
    return None


def check_hashes(name, source, suffix):
    problems, own_lines, directives = [], [], set()
    marks = ("#", ";") if suffix == ".service" else ("#",)
    whole_lines = suffix in WHOLE_LINES_ONLY or name.endswith(".gitignore")
    shell = not whole_lines and suffix != ".toml"
    heredoc = scalar = shell_scalar = code_before = None
    in_string = False
    for line, row in enumerate(source.split("\n"), start=1):
        stripped = row.strip()
        indent = len(row) - len(row.lstrip())
        if heredoc:
            heredoc = None if stripped == heredoc[0] else heredoc
            continue
        if scalar is not None and (not stripped or indent > scalar):
            continue
        scalar = None
        if shell_scalar is not None and stripped and indent <= shell_scalar:
            shell_scalar = None
        comment = not in_string and stripped.startswith(marks)
        if suffix == ".toml" and not comment and (row.count('"""') + row.count("'''")) % 2:
            in_string = not in_string
            continue
        if in_string or (line == 1 and stripped.startswith("#!")):
            continue
        if comment:
            text = stripped.lstrip("#;").strip()
            if DIRECTIVES["hashes"].fullmatch(text):
                directives.add(line)
            else:
                own_lines.append((line, text))
            continue
        if stripped and stripped != "---" and code_before is None:
            code_before = line
        if whole_lines:
            continue
        block = BLOCK_SCALAR.match(row) if suffix in YAML else None
        if block and block.group(2) in SHELL_KEYS:
            shell_scalar = len(block.group(1))
        elif block:
            scalar = len(block.group(1))
        opened = HEREDOC.search(row) if shell else None
        if opened and "<<<" not in row:
            before = row[: opened.start()]
            if "((" not in before and before.count('"') % 2 == 0 and before.count("'") % 2 == 0:
                heredoc = (opened.group(2), line)
        plain_yaml = suffix in YAML and shell_scalar is None and row[YAML_VALUE.match(row).end() :][:1] not in "'\"[{"
        text = trailing_comment(row, plain_yaml)
        if text is not None and not DIRECTIVES["hashes"].fullmatch(text) and not PINNED.match(row):
            problems.append(f"{name}:{line}: a comment after code; a line of its own, or none")
    if heredoc:
        problems.append(f"{name}:{heredoc[1]}: <<{heredoc[0]} does not end; the lines below it were not checked")

    plain = []
    header = True
    for block in blocks_of(own_lines, directives):
        if not block or is_notice(block):
            continue
        first = block[0][0]
        if header and (code_before is None or first < code_before):
            held = sum(1 for _, text in block if text)
            if held > HEADER_LINES:
                problems.append(f"{name}:{first}: a header of {held} lines; at most {HEADER_LINES}")
            for line, text in block:
                if len(text) > LONGEST:
                    problems.append(f"{name}:{line}: a header line of {len(text)} characters; at most {LONGEST}")
        else:
            problems.extend(check_plain(name, block))
            plain.append(first)
        header = False
    return problems, plain


def check_python(name, source):
    problems, own_lines, directives = [], [], set()
    rows = source.split("\n")
    for token in tokenize.generate_tokens(io.StringIO(source).readline):
        if token.type != tokenize.COMMENT:
            continue
        line, column = token.start
        text = token.string.lstrip("#").strip()
        if line == 1 and token.string.startswith("#!"):
            continue
        after_code = bool(rows[line - 1][:column].strip())
        if DIRECTIVES["python"].fullmatch(text):
            directives.update(() if after_code else (line,))
        elif after_code:
            problems.append(f"{name}:{line}: a comment after code; a line of its own, or none")
        else:
            own_lines.append((line, text))

    tree = ast.parse(source)
    docstrings = {
        id(node.body[0])
        for node in ast.walk(tree)
        if isinstance(node, (ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)) and node.body
    }
    for node in ast.walk(tree):
        value = node.value if isinstance(node, ast.Expr) else None
        if not (isinstance(value, ast.JoinedStr) or (isinstance(value, ast.Constant) and isinstance(value.value, str))):
            continue
        if node is tree.body[0] and isinstance(value, ast.Constant):
            held = [row for row in value.value.split("\n") if row.strip()]
            if len(held) > HEADER_LINES:
                problems.append(f"{name}:{node.lineno}: a module docstring of {len(held)} lines; at most {HEADER_LINES}")
            if any(len(row) > LONGEST for row in held):
                problems.append(f"{name}:{node.lineno}: a module docstring line of over {LONGEST} characters")
            continue
        what = "a docstring" if id(node) in docstrings else "a string used as a comment"
        problems.append(f"{name}:{node.lineno}: {what}; one `#` line where the code would mislead, or none")

    plain = []
    for block in blocks_of(own_lines, directives):
        if not block or is_notice(block):
            continue
        problems.extend(check_plain(name, block))
        plain.append(block[0][0])
    return problems, plain


def check_text(name, source, kind, suffix=""):
    if kind == "slashes":
        return check_slashes(name, source, suffix)
    if kind == "python":
        return check_python(name, source)
    return check_hashes(name, source, suffix)


def check(path, name):
    kind = kind_of(path)
    if kind is None:
        return None
    try:
        problems, plain = check_text(name, path.read_text(encoding="utf-8"), kind, path.suffix)
    except (Unreadable, SyntaxError, tokenize.TokenError, ValueError) as error:
        return [f"{name}: cannot be read: {error}"]
    budget = BUDGETS.get(name, 0)
    count = f"{len(plain)} one-line comment{'' if len(plain) == 1 else 's'}"
    if len(plain) > budget:
        lines = ", ".join(str(line) for line in plain)
        problems.append(
            f"{name}: {count} (line {lines}), {budget} allowed. Delete what the code says itself. Where "
            f'a reader would be misled without one, set "{name}": {len(plain)} in BUDGETS in tools/lint-comments.py'
        )
    elif len(plain) < budget:
        change = f"set it to {len(plain)}" if plain else "take its line out"
        problems.append(f"{name}: {count}, BUDGETS allows {budget}; {change} in tools/lint-comments.py")
    return problems


def tracked():
    command = ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"]
    listed = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=True)
    return [ROOT / name for name in listed.stdout.split("\0") if name and (ROOT / name).is_file() and not (ROOT / name).is_symlink()]


SAMPLES = [
    (".rs", "slashes", 1, [], """
// Parts of this file are derived from elsewhere, Copyright Someone,
// licensed GPL-3.0.
#[derive(Parser)]
#[command(name = "x")]
struct Cli {
    /// Printed as help
    #[arg(long)]
    quiet: bool,
}
// SAFETY: the type holds nothing that two threads could share.
unsafe impl Send for Cli {}
// SAFETY: the library declares the function so.
#[allow(dead_code)]
#[link(name = "x")]
unsafe extern "C" {
    fn read(pointer: *const u8) -> u8;
}
// SAFETY: callers hand in a pointer that is valid.
#[inline]
unsafe fn peek(pointer: *const u8) -> u8 {
    // SAFETY: valid, as this function asks of its callers.
    unsafe { *pointer }
}
fn main() {
    let url = "https://example.org/a // not a comment";
    let raw = r#"// neither "is" this"#;
    let brace = '{';
    let quote = '"';
    // i18n: {0} is a fan
    // i18n: second line
    let text = trf(
        "Fan {0}",
        &[&1],
    );
    // SAFETY: the pointer is valid for the call, and
    // nothing else holds it.
    let value = unsafe { read(pointer) };
    // SAFETY: the keyword may stand on the line that carries on.
    let other =
        unsafe { read(pointer) };
    // Measured: the device needs this twice.
    send();
}
"""),
    (".rs", "slashes", 5, [
        "1: a doc comment", "2: a doc comment", "4: a block comment", "5: a comment after code",
        "6: a translator note no text takes", "9: a translator note no text takes",
        "12: a SAFETY note of 4 lines", "17: a SAFETY note not right above `unsafe`", "20: work to do",
        "22: this reads as code", "24: a comment without words",
        "26: an empty translator note", "28: a comment of 101 characters", '30: "used to"',
        "32: a doc comment", "34: a SAFETY note not right above `unsafe`", "37: a SAFETY note not right above `unsafe`",
        "41: a test in the window's crate", "43: a test in the window's crate", "45: a translator note no text takes",
        "49: a test in the window's crate", "51: a test in the window's crate",
    ], """
//! About the crate
/// About the function
fn main() {
    /* a block */
    let a = 1; // after code
    // i18n: above the wrong line
    let b = (
        tr("Text"),
        // i18n: above a method, not a mark
        b.tr("Text"),
    );
    // SAFETY: one,
    // two,
    // three,
    // four.
    let c = unsafe { read() };
    // SAFETY: nothing below is unsafe, so the label
    // is not this comment's to take.
    let d = 2;
    // TODO: tidy this
    step();
    // let e = 3;
    step();
    // ----------
    step();
    // i18n:
    let f = tr("Text");
    // """ + "x" * 101 + """
    step();
    // It used to be otherwise.
}
#[doc = "About"]
fn other() {
    // SAFETY: a line between does not count.
    let g = 1;
    unsafe { read() };
    // SAFETY: an attribute between, and still nothing unsafe below it.
    #[allow(unused)]
    let h = 1;
}
#[cfg(test)]
mod tests {
    #[test]
    fn a() {
        // i18n: tests are left out
        let t = tr("Text");
    }
}
#[tokio::test]
async fn b() {}
#[cfg(all(test, unix))]
fn c() {}
"""),
    (".slint", "slashes", 1, [
        "5: a translator note no text takes", "7: a comment after code",
    ], """
export component Sample {
    // i18n: a heading
    text: @tr("Fans");
    width: 10px;
    // i18n: nothing below takes it
    Text {
        text: "\\{root.name} // not a comment"; // after code
    }
    // An arc cannot close on itself, so a full circle stops just short.
    Path { }
}
"""),
    (".sh", "hashes", 2, [
        "14: a comment after code", "15: 2 comment lines in a row", "18: a comment after code",
    ], """
#!/bin/sh
# Does a thing.
#
#   tools/thing.sh FOLDER
# shellcheck disable=SC2016 # expanded later
set -eu
count=$#
name="${1# }"
cat <<END
# written into the file, not a comment
END
# The container has no display.
run
run again # after code
# first of two
# second of two
shifted=$((1 << 2))
echo "don't" # after code too
"""),
    (".yml", "hashes", 1, [
        "1: a header of 9 lines", "13: a comment after code", "16: a comment after code",
    ], """
# a
# b
# c
# d
# e
# f
# g
# h
# i
name: CI
steps:
  # Only pushes to main save the cache.
  - run: make # after code
  - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
  - run: 'echo "a # b"'
  - name: Don't cache # after code
body:
  - value: |
      ## A heading in the text of a form
      See issue #13 first.
"""),
    (".toml", "hashes", 2, ["8: 2 comment lines in a row", "10: a comment after code"], """
# What the file is for.
[package]
description = \"\"\"
# A heading in a text, not a comment
\"\"\"
# The \"\"\" in a comment opens no string.
version = "1"
# first of two
# second of two
name = "x" # after code
"""),
    (".service", "hashes", 2, ['4: "no longer"', "6: 2 comment lines in a row"], """
# systemd user unit.
[Unit]
Description=Sample # part of the value, not a comment
; No longer started by hand.
Wants=sample.target
; first of two
; second of two
"""),
    (".py", "python", 1, [
        "13: a docstring", "14: a comment after code", "20: a docstring",
        "25: a string used as a comment",
    ], '''
#!/usr/bin/env python3
"""Does a thing.

    tools/thing.py FILE
"""

SAMPLE = """
# inside a string
"""


def run():
    """Runs."""
    value = 1  # after code
    # Sorted, so that two runs write the same file.
    return [value]  # fmt: skip


class Problem(Exception):
    """Something this tool cannot work with."""


def other():
    value = 1
    "explains the next line"
    return value  # type: ignore
'''),
]


def self_test():
    for suffix, kind, plain_wanted, wanted, source in SAMPLES:
        name = f"crates/coldplate-ui/{'ui' if suffix == '.slint' else 'src'}/sample{suffix}"
        problems, plain = check_text(name, source.lstrip("\n"), kind, suffix)
        found = sorted((int(line), rest) for line, rest in (p.split(":", 2)[1:] for p in problems))
        found = [f"{line}:{rest}" for line, rest in found]
        assert len(found) == len(wanted) and all(
            got.startswith(want) for got, want in zip(found, wanted)
        ), f"{suffix}: wanted {wanted}, found {found}"
        assert len(plain) == plain_wanted, f"{suffix}: {len(plain)} comments counted, wanted {plain_wanted}"
    print("the self-test passed")


def main():
    parser = argparse.ArgumentParser(description="Keeps comments to the bare minimum.")
    parser.add_argument("files", nargs="*", type=Path, help="check only these; left out, every file git knows or would add")
    parser.add_argument("--self-test", action="store_true", help="try the lint on samples and exit")
    arguments = parser.parse_args()
    if arguments.self_test:
        self_test()
        return 0

    problems = []
    checked = set()
    for path in arguments.files or tracked():
        try:
            name = path.resolve().relative_to(ROOT).as_posix()
        except ValueError:
            name = None
        if name is None or not path.is_file():
            print(f"lint-comments: not a file in the repository: {path}", file=sys.stderr)
            return 2
        found = check(path, name)
        if found is not None:
            checked.add(name)
            problems.extend(found)
    if not arguments.files:
        for name in sorted(set(BUDGETS) - checked):
            problems.append(f"BUDGETS names {name}, which is not a file with comments to check; take its line out")
    for line in problems:
        print(line)
    if problems:
        print(f"{len(problems)} problem(s)", file=sys.stderr)
        return 1
    print(f"{len(checked)} file(s): fine")
    return 0


if __name__ == "__main__":
    sys.exit(main())
