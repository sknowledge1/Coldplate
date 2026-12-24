#!/usr/bin/env python3
import argparse
import ast
import bisect
import io
import re
import subprocess
import sys
import textwrap
import tokenize
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
SAFETY_LINES = 3
NOTE = "i18n:"
SAFETY = "SAFETY:"

HASHES = {".sh", ".bash", ".toml", ".yml", ".yaml", ".service", ".rules", ".desktop", ".hex"}
CONTAINER_NAMES = {"Containerfile", "Dockerfile"}
LINE_NAMES = {".gitignore", ".gitattributes", ".dockerignore", ".containerignore", ".editorconfig"}
HASH_NAMES = CONTAINER_NAMES | LINE_NAMES
SUFFIXES = {
    ".rs": "rust",
    ".slint": "slint",
    ".js": "js",
    ".mjs": "js",
    ".cjs": "js",
    ".css": "css",
    ".html": "markup",
    ".htm": "markup",
    ".xml": "markup",
    ".svg": "markup",
    ".sql": "sql",
    ".py": "python",
    **{suffix: "hashes" for suffix in HASHES},
}
WHOLE_LINES_ONLY = {".service", ".rules", ".desktop", ".hex"}
SEMICOLONS = {".service", ".editorconfig"}
YAML = {".yml", ".yaml"}
SHELL_KEYS = {"run", "script"}
SHELLS = {".sh", ".bash"}

EXTRACTED = re.compile(
    r"crates/[^/]+/src/.+\.rs|crates/coldplate-ui/ui/[^/]+\.slint|crates/coldplate-engine/src/web/page\.js"
    r"|collect_devices/source/(?:[^/]+/)?[^/]+\.rs|collect_devices/source/[^/]+\.slint"
)
MARKS = {
    "rust": re.compile(r'(?<![\w.])(?:tr|trf|trn|trc|tr_static|trc_static|tr_later)\s*\(\s*(?:r#*)?"'),
    "slint": re.compile(r'@tr\s*\(\s*"'),
    "js": re.compile(r'(?<![\w.])(?:trc|trf|tr)\(\s*"'),
}
TESTS = re.compile(r"#\[cfg\(test\)\]\s*mod\s+\w+\s*\{")
WINDOW = "crates/coldplate-ui/"
WINDOW_TEST = re.compile(r"#\s*!?\s*\[\s*(?:(?:\w+::)*test\s*[\](]|cfg(?:_attr)?\s*\([^\]]*\btest\b)")
DOC_ATTRIBUTE = re.compile(r"#\s*!?\s*\[\s*(?:doc\s*=|cfg_attr\s*\([^\]]*\bdoc\s*=)")
ATTRIBUTE_ROW = re.compile(r"\s*#!?\[.*\]\s*")
HEREDOC = re.compile(r"<<-?\s*\\?(['\"]?)([\w.\-]+)\1")
BLOCK_SCALAR = re.compile(
    r"^(\s*(?:-\s+)*)(?:(?P<key>\"[^\"]*\"|'[^']*'|[\w.\-]+)\s*:\s+)?[|>](?:[+-]?\d?|\d[+-])"
    r"(?:\s+(?P<comment>#.*))?\s*$"
)
YAML_VALUE = re.compile(r"^\s*(?:-\s+)*(?:[\w.\-]+:\s+)?")

ALLOWED = {
    "rust": "only `// i18n:` notes for translators and `// SAFETY:` notes stay",
    "slint": "only `// i18n:` notes for translators stay",
    "js": "only `// i18n:` notes for translators stay",
}
NONE_STAY = "none stay here, not even a header, a licence notice or a tool directive"
DOC = (
    "a doc comment; none stay. A command's help is written as clap attributes, "
    'such as #[command(about = "...")] and #[arg(help = "...")]'
)
NOT_TAKEN = "a translator note no text takes; it belongs on the line right above the one with tr( or @tr("
NOT_ABOVE_UNSAFE = (
    "a SAFETY note not right above `unsafe`; it belongs on the line above "
    "the code with `unsafe`, and no other comment takes the label"
)
DOCSTRING = "Python files hold none: a tool's help goes in argparse's description and help strings"


class Unreadable(Exception):
    pass


def kind_of(name, first_line=""):
    path = PurePosixPath(name)
    if path.name in HASH_NAMES:
        return "hashes"
    if path.suffix in SUFFIXES:
        return SUFFIXES[path.suffix]
    if re.match(r"#!.*\bpython", first_line):
        return "python"
    if re.match(r"#!.*\bnode\b", first_line):
        return "js"
    return "hashes" if re.match(r"#!.*\b(ba|da|z|k)?sh\b", first_line) else None


def lines_of(source):
    starts = [0]
    for found in re.finditer("\n", source):
        starts.append(found.end())
    return lambda at: bisect.bisect_right(starts, at)


def comment_of(count):
    return "a comment" if count == 1 else f"{count} comment lines"


def runs(lines):
    run = []
    for line in sorted(lines):
        if run and line != run[-1] + 1:
            yield run
            run = []
        run.append(line)
    if run:
        yield run


class Reader:
    def __init__(self, source):
        self.source = source
        self.code = list(source)
        self.comments = []
        self.line_at = lines_of(source)

    def blank(self, start, end):
        for index in range(start, end):
            if self.code[index] != "\n":
                self.code[index] = " "

    def own(self, start):
        return not self.source[self.source.rfind("\n", 0, start) + 1 : start].strip()

    def comment(self, start, end, text=None):
        self.comments.append((self.line_at(start), self.own(start), text))
        self.blank(start, end)

    def quoted(self, start, multiline=False):
        quote = self.source[start]
        at = start + 1
        while at < len(self.source) and self.source[at] != quote:
            if self.source[at] == "\n" and not multiline:
                break
            at += 2 if self.source[at] == "\\" else 1
        if at >= len(self.source) or self.source[at] != quote:
            raise Unreadable(f"line {self.line_at(start)}: a string does not end")
        self.blank(start + 1, at)
        return at + 1

    def block(self, start, nested=False):
        depth = 1
        at = start + 2
        while depth and at < len(self.source):
            if nested and self.source.startswith("/*", at):
                depth += 1
                at += 2
            elif self.source.startswith("*/", at):
                depth -= 1
                at += 2
            else:
                at += 1
        if depth:
            raise Unreadable(f"line {self.line_at(start)}: a block comment does not end")
        self.comment(start, at)
        return at

    def line_comment(self, start):
        end = self.source.find("\n", start)
        end = len(self.source) if end < 0 else end
        self.comment(start, end, self.source[start:end].rstrip())
        return end

    def result(self):
        return self.comments, "".join(self.code)


SLASH_TOKEN = re.compile(r"//|/\*|\"|'|\b[bc]?r(#*)\"")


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
    reader = Reader(source)
    at = 0
    while found := SLASH_TOKEN.search(source, at):
        start = found.start()
        token = found.group()
        try:
            if token == "//":
                at = reader.line_comment(start)
            elif token == "/*":
                at = reader.block(start, nested=rust)
            elif token == '"':
                if rust:
                    at = reader.quoted(start, multiline=True)
                else:
                    at = slint_string_end(source, start + 1)
                    reader.blank(start + 1, at - 1)
            elif token == "'":
                if not rust:
                    at = start + 1
                elif source.startswith("\\", start + 1):
                    at = source.index("'", start + 3) + 1
                    reader.blank(start + 1, at - 1)
                elif source.startswith("'", start + 2):
                    at = start + 3
                    reader.blank(start + 1, at - 1)
                else:
                    at = start + 1
            else:
                closing = '"' + found.group(1)
                at = source.index(closing, found.end()) + len(closing)
                reader.blank(found.end(), at - len(closing))
        except (IndexError, ValueError):
            raise Unreadable(f"line {reader.line_at(start)}: a string does not end") from None
    return reader.result()


JS_TOKEN = re.compile(r"//|/\*|<!--|--|[\"'`/{}]")
JS_WORDS = {
    "return", "typeof", "case", "do", "else", "in", "of", "new", "delete", "void", "throw", "instanceof",
    "yield", "await",
}


def regex_may_start(code, at):
    before = "".join(code[max(0, at - 200) : at]).rstrip()
    if before.endswith(("++", "--")):
        return False
    if not before or before[-1] in "(,=:[!&|?{};+-*%<>~^}":
        return True
    word = re.search(r"[\w$]+$", before)
    return bool(word) and word.group() in JS_WORDS


def read_js(source):
    reader = Reader(source)
    depths = []

    def template(start):
        at = start
        while at < len(source):
            if source[at] == "\\":
                at += 2
            elif source[at] == "`":
                reader.blank(start, at)
                return at + 1
            elif source.startswith("${", at):
                reader.blank(start, at)
                depths.append(0)
                return at + 2
            else:
                at += 1
        raise Unreadable(f"line {reader.line_at(start)}: a template literal does not end")

    at = source.index("\n") if source.startswith("#!") and "\n" in source else 0
    while found := JS_TOKEN.search(source, at):
        start = found.start()
        token = found.group()
        if token == "//" or token == "<!--" or (token == "--" and source.startswith(">", start + 2) and reader.own(start)):
            at = reader.line_comment(start)
        elif token == "--":
            at = start + 2
        elif token == "/*":
            at = reader.block(start)
        elif token in "\"'":
            at = reader.quoted(start)
        elif token == "`":
            at = template(start + 1)
        elif token == "{":
            if depths:
                depths[-1] += 1
            at = start + 1
        elif token == "}":
            if depths and depths[-1] == 0:
                depths.pop()
                at = template(start + 1)
            else:
                if depths:
                    depths[-1] -= 1
                at = start + 1
        elif regex_may_start(reader.code, start):
            at = start + 1
            in_class = False
            while at < len(source) and (in_class or source[at] != "/"):
                if source[at] == "\n":
                    raise Unreadable(f"line {reader.line_at(start)}: a regular expression does not end")
                if source[at] == "\\":
                    at += 1
                elif source[at] == "[":
                    in_class = True
                elif source[at] == "]":
                    in_class = False
                at += 1
            reader.blank(start + 1, at)
            at += 1
        else:
            at = start + 1
    return reader.result()


def closing_of(code, at, pair):
    depth = 1
    while depth and at < len(code):
        depth += {pair[0]: 1, pair[1]: -1}.get(code[at], 0)
        at += 1
    return at


def blocks_of(rows):
    block = []
    for line, text in sorted(rows):
        if block and line != block[-1][0] + 1:
            yield block
            block = []
        block.append((line, text))
    if block:
        yield block


def check_slashes(name, source, kind):
    rust = kind == "rust"
    comments, code = read_js(source) if kind == "js" else read_slashes(source, rust)
    allowed = ALLOWED[kind]
    rows = code.split("\n")
    starts = [0]
    for row in rows:
        starts.append(starts[-1] + len(row) + 1)
    problems, own_lines = [], []

    for found in DOC_ATTRIBUTE.finditer(code) if rust else ():
        problems.append(f"{name}:{code.count(chr(10), 0, found.start()) + 1}: {DOC}")
    for line, own, text in comments:
        if text is None:
            problems.append(f"{name}:{line}: a block comment; {allowed}")
        elif rust and (text.startswith("//!") or (text.startswith("///") and not text.startswith("////"))):
            problems.append(f"{name}:{line}: {DOC}")
        elif not own:
            problems.append(f"{name}:{line}: a comment after code; {allowed}, each on a line of its own")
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
        if not EXTRACTED.fullmatch(name) or last + 1 >= len(starts):
            return False
        for found in MARKS[kind].finditer(marked, starts[last]):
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

    labels = (NOTE, SAFETY) if rust else (NOTE,)
    for block in blocks_of(own_lines):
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
                    problems.append(f"{name}:{line}: {NOT_TAKEN}")
            elif rust and text.startswith(SAFETY):
                while end < len(block) and not block[end][1].startswith(labels):
                    end += 1
                if end < len(block) or not above_unsafe(last):
                    problems.append(f"{name}:{line}: {NOT_ABOVE_UNSAFE}")
                else:
                    if end - at > SAFETY_LINES:
                        problems.append(f"{name}:{line}: a SAFETY note of {end - at} lines; at most {SAFETY_LINES}")
                    if text == SAFETY and end - at == 1:
                        problems.append(f"{name}:{line}: an empty SAFETY note")
            else:
                while end < len(block) and not block[end][1].startswith(labels):
                    end += 1
                problems.append(f"{name}:{line}: {comment_of(end - at)}; {allowed}")
            at = end
    return problems


CSS_TOKEN = re.compile(r"/\*|//|[\"']|(?<![\w-])url\(\s*(?![\s\"')])", re.I)


def read_css(source):
    reader = Reader(source)
    at = 0
    while found := CSS_TOKEN.search(source, at):
        start = found.start()
        token = found.group()
        if token == "/*":
            at = reader.block(start)
        elif token == "//":
            at = reader.line_comment(start)
        elif token in "\"'":
            at = reader.quoted(start)
        else:
            end = source.find(")", found.end())
            if end < 0:
                raise Unreadable(f"line {reader.line_at(start)}: url( does not end")
            reader.blank(found.end(), end)
            at = end + 1
    return reader.result()


SQL_TOKEN = re.compile(r"--|/\*|[\"'`\[]")


def read_sql(source):
    reader = Reader(source)
    at = 0
    while found := SQL_TOKEN.search(source, at):
        start = found.start()
        token = found.group()
        if token == "--":
            at = reader.line_comment(start)
        elif token == "/*":
            at = reader.block(start)
        else:
            closing = "]" if token == "[" else token
            end = source.find(closing, start + 1)
            if end < 0:
                raise Unreadable(f"line {reader.line_at(start)}: a string does not end")
            reader.blank(start + 1, end)
            at = end + 1
    return reader.result()


def check_blocks(name, source, read):
    comments, _ = read(source)
    problems = []
    for line, own, _ in comments:
        problems.append(f"{name}:{line}: {'a comment' if own else 'a comment after code'}; {NONE_STAY}")
    return problems


MARKUP_TAG = re.compile(r"<(/?)([A-Za-z][\w:.\-]*)")
EMBEDDED = {"script": "js", "style": "css"}
DECLARATION = re.compile(r"<!(DOCTYPE|ENTITY|ELEMENT|ATTLIST|NOTATION)\b", re.I)
ATTRIBUTE = re.compile(r"([^\s=/>\"']+)\s*=\s*(\"[^\"]*\"|'[^']*')")


def check_markup(name, source):
    line_at = lines_of(source)
    html = PurePosixPath(name).suffix in (".html", ".htm")
    problems = []

    def embedded(start, end, kind):
        padded = re.sub(r"[^\n]", " ", source[:start]) + source[start:end]
        problems.extend(check_text(name, padded, kind))

    def declaration_end(at):
        quote, depth = None, 0
        while at < len(source):
            char = source[at]
            if quote:
                quote = None if char == quote else quote
            elif source.startswith("<!--", at):
                end = source.find("-->", at + 4)
                if end < 0:
                    break
                problems.append(f"{name}:{line_at(at)}: a comment; {NONE_STAY}")
                at = end + 3
                continue
            elif char in "\"'":
                quote = char
            elif char == "[":
                depth += 1
            elif char == "]" and depth:
                depth -= 1
            elif char == ">" and not depth:
                return at + 1
            at += 1
        raise Unreadable(f"line {line_at(at)}: <! does not end")

    at = 0
    while (start := source.find("<", at)) >= 0:
        bogus = (html and source.startswith("<?", start)) or (
            html and source.startswith("</", start) and not re.match(r"</[A-Za-z>]", source[start:])
        )
        if source.startswith("<!--", start):
            end = source.find("-->", start + 4)
            if end < 0:
                raise Unreadable(f"line {line_at(start)}: <!-- does not end")
            problems.append(f"{name}:{line_at(start)}: a comment; {NONE_STAY}")
            at = end + 3
            continue
        if source.startswith("<![CDATA[", start):
            end = source.find("]]>", start)
            if end < 0:
                raise Unreadable(f"line {line_at(start)}: <![CDATA[ does not end")
            at = end + 3
            continue
        if source.startswith("<!", start):
            kept = DECLARATION.match(source, start)
            if kept and not (html and kept.group(1).upper() != "DOCTYPE"):
                at = declaration_end(start + 2)
                continue
            bogus = True
        if bogus:
            end = source.find(">", start)
            if end < 0:
                raise Unreadable(f"line {line_at(start)}: {source[start:start + 2]} does not end")
            problems.append(f"{name}:{line_at(start)}: a comment; {NONE_STAY}")
            at = end + 1
            continue
        if source.startswith("<?", start):
            end = source.find("?>", start)
            if end < 0:
                raise Unreadable(f"line {line_at(start)}: <? does not end")
            at = end + 2
            continue
        tag = MARKUP_TAG.match(source, start)
        if not tag:
            at = start + 1
            continue
        at = tag.end()
        quote = None
        while at < len(source) and (quote or source[at] != ">"):
            if quote:
                quote = None if source[at] == quote else quote
            elif source[at] in "\"'":
                quote = source[at]
            at += 1
        for attribute in ATTRIBUTE.finditer(source, tag.end(), at):
            kind = "css" if attribute.group(1).lower() == "style" else None
            kind = "js" if re.fullmatch(r"on[a-z]{3,}", attribute.group(1).lower()) else kind
            if kind:
                embedded(attribute.start(2) + 1, attribute.end(2) - 1, kind)
        at += 1
        inner = EMBEDDED.get(tag.group(2).lower())
        if inner and not tag.group(1) and source[at - 2] != "/":
            closing = re.compile(rf"</{tag.group(2)}\s*>", re.I).search(source, at)
            if not closing:
                raise Unreadable(f"line {line_at(start)}: <{tag.group(2)}> does not end")
            embedded(at, closing.start(), inner)
            at = closing.end()
    return problems


WORD_START = " \t\n;|&()<>"
NO_OP = re.compile(r"\s*:\s+[^\s$<>|;&][^$<>|;&]*$")


QUOTES = ("'", '"', "$'")


def shell_scan(row, stack, braces):
    at = 0
    before = stack[-1][-1] if stack else "\n"
    heredocs = []
    while at < len(row):
        char = row[at]
        top = stack[-1] if stack else None
        if top in ("'", "$'"):
            if char == "\\" and top == "$'":
                at += 2
                continue
            if char == "'":
                stack.pop()
        elif top == '"':
            if char == "\\":
                at += 2
                continue
            if char == '"':
                stack.pop()
            elif row.startswith("$(", at):
                stack.append("$(")
                at += 2
                before = "("
                continue
        elif char == "\\":
            before = "\\"
            at += 2
            continue
        elif row.startswith("$'", at):
            stack.append("$'")
            before = "'"
            at += 2
            continue
        elif row.startswith("<<<", at):
            before = "<"
            at += 3
            continue
        elif row.startswith("<<", at) and "((" not in row[:at] and (opened := HEREDOC.match(row, at)):
            heredocs.append((opened.group(2), row[:at]))
            before = "x"
            at = opened.end()
            continue
        elif char in "'\"":
            stack.append(char)
        elif row.startswith("$(", at):
            stack.append("$(")
            before = "("
            at += 2
            continue
        elif char == "(":
            stack.append("(")
        elif char == ")" and top in ("(", "$("):
            stack.pop()
        elif row.startswith("${", at):
            braces += 1
            before = "{"
            at += 2
            continue
        elif char == "}" and braces:
            braces -= 1
        elif char == "#" and not braces and before in WORD_START:
            return at, braces, heredocs
        before = char
        at += 1
    return None, braces, heredocs


def heredoc_kind(before, container):
    if re.search(r"(?:^|[;&|(])\s*:\s*$", before):
        return "colon"
    if re.search(r"(?:^|[\s;&|(/])python3?(?:\.\d+)?(?=\s|$)", before):
        return "python"
    if re.search(r"(?:^|[\s;&|(/])(?:ba|da|z|k)?sh(?=\s|$)|\$\(\s*cat\s*$", before):
        return "shell"
    if container and re.match(r"\s*RUN\b", before, re.I):
        return "shell"
    return None


def shifted(problems, name, by):
    pattern = re.compile(rf"^{re.escape(name)}:(\d+):")
    return [pattern.sub(lambda found: f"{name}:{int(found.group(1)) + by}:", problem) for problem in problems]


def check_heredoc(name, body, found, problems):
    terminator, kind, first, rows = body
    if kind == "colon":
        problems.append(f"{name}:{first - 1}: a heredoc fed to `:`, which is a block comment; {NONE_STAY}")
    elif kind == "shell":
        read_shell(name, rows, first, found, problems)
    elif kind == "python":
        try:
            problems.extend(shifted(check_python(name, textwrap.dedent("\n".join(rows))), name, first - 1))
        except (SyntaxError, tokenize.TokenError, ValueError):
            found.extend((first + index, True) for index, row in enumerate(rows) if row.strip().startswith("#"))


def read_shell(name, rows, first, found, problems, container=False, shebang=False):
    stack, braces = [], 0
    pending, body = [], None
    for index, row in enumerate(rows):
        line = first + index
        if body is not None:
            if row.strip() != body[0]:
                body[3].append(row)
                continue
            check_heredoc(name, body, found, problems)
            body = None
        elif not (shebang and line == 1 and row.startswith("#!")):
            quoted = bool(stack) and stack[-1] in QUOTES
            column, braces, opened = shell_scan(row, stack, braces)
            if column is not None:
                found.append((line, not row[:column].strip()))
            elif quoted and row.strip().startswith("#"):
                found.append((line, True))
            if not quoted and NO_OP.match(row):
                problems.append(f"{name}:{line}: a `:` that carries text, which is a comment; {NONE_STAY}")
            pending.extend((terminator, heredoc_kind(before, container)) for terminator, before in opened)
        if pending:
            body = [*pending.pop(0), line + 1, []]
    if body is not None:
        problems.append(f"{name}:{body[2] - 1}: <<{body[0]} does not end; the lines below it were not checked")


def yaml_quote_end(row, at, quote):
    while at < len(row):
        if quote == '"' and row[at] == "\\":
            at += 2
            continue
        if row[at] == quote:
            if quote == "'" and row.startswith("''", at):
                at += 2
                continue
            return at + 1
        at += 1
    return None


def yaml_comment(rest, before, depth):
    quote = None
    at = 0
    while at < len(rest):
        char = rest[at]
        if quote:
            if quote == '"' and char == "\\":
                at += 2
                continue
            quote = None if char == quote else quote
        elif depth and char in "'\"" and before in " ,[{":
            quote = char
        elif char in "[{" and (depth or not rest[:at].strip()):
            depth += 1
        elif char in "]}" and depth:
            depth -= 1
        elif char == "#" and before.isspace():
            return True, depth
        before = char
        at += 1
    return False, depth


def read_yaml(name, rows, found, problems):
    block, quote, depth = None, None, 0
    for index, row in enumerate(rows):
        line = index + 1
        stripped = row.strip()
        indent = len(row) - len(row.lstrip())
        if block is not None:
            if not stripped or indent > block[0]:
                block[3].append(row)
                continue
            if block[1]:
                read_shell(name, block[3], block[2], found, problems)
            block = None
        if quote is not None:
            end = yaml_quote_end(row, 0, quote)
            if end is None:
                continue
            quote = None
            comment, depth = yaml_comment(row[end:], row[end - 1], depth)
        elif stripped.startswith("#"):
            found.append((line, True))
            continue
        elif opened := (None if depth else BLOCK_SCALAR.match(row)):
            if opened.group("comment"):
                found.append((line, False))
            lead = opened.group(1)
            parent = len(lead) if opened.group("key") else (lead.rfind("-") if "-" in lead else indent - 1)
            block = [parent, (opened.group("key") or "").strip("\"'") in SHELL_KEYS, line + 1, []]
            continue
        else:
            at = 0 if depth else YAML_VALUE.match(row).end()
            if not depth and row[at : at + 1] in ("'", '"'):
                end = yaml_quote_end(row, at + 1, row[at])
                if end is None:
                    quote = row[at]
                    continue
                comment, depth = yaml_comment(row[end:], row[end - 1], depth)
            else:
                comment, depth = yaml_comment(row[at:], " ", depth)
        if comment:
            found.append((line, False))
    if block is not None and block[1]:
        read_shell(name, block[3], block[2], found, problems)


TOML_TOKEN = re.compile(r"\"\"\"|'''|[\"'#]")


def read_toml(source):
    reader = Reader(source)
    at = 0
    while found := TOML_TOKEN.search(source, at):
        start = found.start()
        token = found.group()
        if token == "#":
            at = reader.line_comment(start)
            continue
        at = found.end()
        while at < len(source) and not source.startswith(token, at):
            if source[at] == "\n" and len(token) == 1:
                break
            at += 2 if source[at] == "\\" and token[0] == '"' else 1
        if not source.startswith(token, at):
            raise Unreadable(f"line {reader.line_at(start)}: a string does not end")
        for _ in range(2 if len(token) == 3 else 0):
            at += source.startswith(token[0], at + 3)
        reader.blank(found.end(), at)
        at += len(token)
    return reader.result()


def check_hashes(name, source):
    path = PurePosixPath(name)
    problems, found = [], []
    rows = source.split("\n")
    if path.name in LINE_NAMES or path.suffix in WHOLE_LINES_ONLY:
        marks = ("#", ";") if path.suffix in SEMICOLONS or path.name in SEMICOLONS else ("#",)
        found = [(line, True) for line, row in enumerate(rows, start=1) if row.strip().startswith(marks)]
    elif path.suffix == ".toml":
        found = [(line, own) for line, own, _ in read_toml(source)[0]]
    elif path.suffix in YAML:
        read_yaml(name, rows, found, problems)
    else:
        container = path.name in CONTAINER_NAMES
        read_shell(name, rows, 1, found, problems, container, not container and (path.suffix in SHELLS or path.suffix not in SUFFIXES))
    for line, own in found:
        if not own:
            problems.append(f"{name}:{line}: a comment after code; {NONE_STAY}")
    for run in runs({line for line, own in found if own}):
        problems.append(f"{name}:{run[0]}: {comment_of(len(run))}; {NONE_STAY}")
    return problems


TEXTS = tuple(getattr(ast, kind) for kind in ("JoinedStr", "TemplateStr") if hasattr(ast, kind))


def check_python(name, source):
    problems, own_lines = [], []
    rows = source.split("\n")
    for token in tokenize.generate_tokens(io.StringIO(source).readline):
        if token.type != tokenize.COMMENT:
            continue
        line, column = token.start
        if line == 1 and token.string.startswith("#!"):
            continue
        if rows[line - 1][:column].strip():
            problems.append(f"{name}:{line}: a comment after code; {NONE_STAY}")
        else:
            own_lines.append(line)
    for run in runs(own_lines):
        problems.append(f"{name}:{run[0]}: {comment_of(len(run))}; {NONE_STAY}")

    tree = ast.parse(source)
    docstrings = {
        id(node.body[0])
        for node in ast.walk(tree)
        if isinstance(node, (ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)) and node.body
    }
    for node in ast.walk(tree):
        value = node.value if isinstance(node, ast.Expr) else None
        if not (isinstance(value, TEXTS) or (isinstance(value, ast.Constant) and isinstance(value.value, (str, bytes)))):
            continue
        if tree.body and node is tree.body[0]:
            what = "a module docstring"
        elif id(node) in docstrings:
            what = "a docstring"
        else:
            what = "a string used as a comment"
        problems.append(f"{name}:{node.lineno}: {what}; {DOCSTRING}")
    return problems


def check_text(name, source, kind):
    if kind in ALLOWED:
        return check_slashes(name, source, kind)
    if kind == "css":
        return check_blocks(name, source, read_css)
    if kind == "sql":
        return check_blocks(name, source, read_sql)
    if kind == "markup":
        return check_markup(name, source)
    if kind == "python":
        return check_python(name, source)
    return check_hashes(name, source)


def check(path, name):
    first = ""
    if PurePosixPath(name).suffix not in SUFFIXES:
        with path.open("rb") as file:
            first = file.readline(200).decode("utf-8", "replace")
    kind = kind_of(name, first)
    if kind is None:
        return None
    try:
        problems = check_text(name, path.read_text(encoding="utf-8"), kind)
        return sorted(problems, key=lambda problem: int(problem[len(name) + 1 :].split(":", 1)[0]))
    except (Unreadable, SyntaxError, tokenize.TokenError, ValueError) as error:
        return [f"{name}: cannot be read: {error}"]


def tracked():
    command = ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"]
    listed = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=True)
    return [ROOT / name for name in listed.stdout.split("\0") if name and (ROOT / name).is_file() and not (ROOT / name).is_symlink()]


SAMPLES = [
    ("crates/coldplate-ui/src/allowed.rs", [], """
#[derive(Parser)]
#[command(name = "x", about = "Printed as help")]
struct Cli {
    #[arg(long, help = "Printed as help")]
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
    let url = "https://example.org/a // not a comment /* nor this */";
    let raw = r#"// neither "is" this"#;
    let brace = '{';
    let quote = '"';
    let slash = '/';
    let life: &'static str = "x";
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
    let path = "a/*b";
}
"""),
    ("collect_devices/source/folder/sample.rs", [], """
fn said() {
    // i18n: {0} is a folder
    let text = trf("Saved in {0}", &[&folder]);
}
"""),
    ("crates/coldplate-ui/src/refused.rs", [
        "1: a doc comment", "2: a doc comment", "4: a block comment", "5: a comment after code",
        "6: a translator note no text takes", "9: a translator note no text takes",
        "12: a SAFETY note of 4 lines", "17: a SAFETY note not right above", "20: 2 comment lines",
        "23: an empty translator note", "25: a comment after code", "26: a comment;", "28: a comment;",
        "30: a doc comment", "31: a doc comment", "33: a SAFETY note not right above",
        "36: a SAFETY note not right above", "39: a translator note no text takes", "40: a comment;",
        "43: a test in the window's crate", "45: a test in the window's crate",
        "47: a translator note no text takes", "51: a test in the window's crate",
        "53: a test in the window's crate",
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
    // Measured: the device needs this twice.
    // A second line.
    send();
    // i18n:
    let f = tr("Text");
    let g = 1; // i18n: a note after code
    // Parts of this file are derived from elsewhere, Copyright Someone, licensed GPL-3.0.
    let h = 1;
    //// four slashes
}
#[doc = "About"]
#[cfg_attr(feature = "x", doc = "About")]
fn other() {
    // SAFETY: a line between does not count.
    let g = 1;
    unsafe { read() };
    // SAFETY: an attribute between, and still nothing unsafe below it.
    #[allow(unused)]
    let h = 1;
    // i18n: a note
    // and a plain line under it
    let i = tr("Text");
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
    ("crates/coldplate-ui/ui/sample.slint", [
        "5: a translator note no text takes", "7: a comment after code", "9: a comment;",
        "11: a comment;", "12: a block comment",
    ], r'''
export component Sample {
    // i18n: a heading
    text: @tr("Fans");
    width: 10px;
    // i18n: nothing below takes it
    Text {
        text: "\{root.name} // not a comment /* nor this */"; // after code
    }
    // An arc cannot close on itself.
    Path { }
    /// three slashes
    /* a block */
}
'''),
    ("crates/coldplate-engine/src/web/page.js", ["16: a translator note no text takes"], r'''
#!/usr/bin/env node
const url = "https://example.org/a";
const other = 'it\'s // not a comment';
const shown = `${url} // not ${`nested // ${"x"}`} /* either */`;
const re = /\/\/ not a comment [/*]/g;
const half = total / 2 / 3;
const letters = typed.replace(/[^A-Z0-9]/g, "");
const speeds = [
  // i18n: the fastest speed
  tr("Fastest"),
  trc("context", "Text"),
];
if (ok) { return /x/.test(text); }
const obj = { a: `${{ b: 1 }.b}` };
const ratio = (a + b) / (c + d) / 2;
// i18n: nothing below takes it
const plain = 1;
'''),
    ("tools/telemetry/sample.js", [
        "1: a comment;", "2: a comment after code", "3: a block comment", "4: a block comment",
        "7: a translator note no text takes", "9: a block comment", "10: a comment;",
    ], """
// a plain comment
const a = 1; // after code
/* a block */
/**
 * a doc block
 */
// i18n: no text is taken from this file
const b = tr("Text");
const c = "x"; /* after */
// SAFETY: no unsafe in JS
"""),
    ("crates/coldplate-engine/src/web/page.css", ["5: a comment;", "7: a comment after code", "10: a comment after code"], """
:root {
  --window: #0b1016;
  --x--y: 1px;
}
/* a comment */
.a { background: url(http://example.org/a.png); }
.b { content: "/* not a comment */"; } /* after */
.c { background: url(data:image/svg+xml;utf8,<svg/*x*/>); }
.d {
  color: red; /* a block
  over lines */
}
"""),
    ("crates/coldplate-engine/src/web/sample.html", [
        "2: a comment;", "6: a comment after code", "9: a comment after code", "13: a comment;",
    ], """
<!DOCTYPE html>
<!-- a comment -->
<html>
<head title="<!-- not a comment -->">
<style>
a { color: red; } /* a style comment */
</style>
<script>
const a = "<!-- not a comment -->"; // a script comment
</script>
</head>
<body>
<p>text</p> <!--
over lines -->
<script src="/page.js"></script>
</body>
</html>
"""),
    ("packaging/sample.metainfo.xml", ["2: a comment;", "6: a comment;"], """
<?xml version="1.0" encoding="UTF-8"?>
<!-- Copyright 2026 Someone, licensed CC0-1.0 -->
<component>
  <p>Needs --unknown-bytes.</p>
  <code><![CDATA[ <!-- not a comment --> ]]></code>
  <!-- a comment -->
</component>
"""),
    ("assets/sample.svg", ["2: a comment;", "3: a comment;"], """
<svg xmlns="http://www.w3.org/2000/svg">
<!-- Created with an editor -->
<style>/* a style comment */</style>
<path d="M0 0" fill="#000"/>
</svg>
"""),
    ("tools/telemetry/sample.sql", ["1: a comment;", "3: a comment after code", "7: a comment;"], """
-- a comment
CREATE TABLE a (
  name TEXT DEFAULT 'a -- not a comment', -- after code
  note TEXT DEFAULT 'it''s /* not a comment */',
  "odd--name" INTEGER
);
/* a block */
SELECT 1 - -1;
"""),
    ("tools/sample.sh", [
        "2: 4 comment lines", "13: a comment after code", "15: a comment after code", "17: a comment;",
    ], """
#!/bin/sh
# Does a thing.
#
#   tools/thing.sh FOLDER
# shellcheck disable=SC2016
set -eu
count=$#
name="${1# }"
trimmed=${name#prefix}
cat <<END
# written into the file, not a comment
END
run again # after code
shifted=$((1 << 2))
echo "don't # quoted" 'a # b' # after code too
echo a#b
# Parts of this file are derived from elsewhere, Copyright Someone, licensed MIT.
"""),
    ("tools/run-sample", ["2: a comment after code"], """
#!/bin/bash
echo hi # after
"""),
    (".github/workflows/sample.yml", [
        "1: a comment;", "4: a comment;", "5: a comment after code", "6: a comment after code",
        "8: a comment after code", "10: a comment;", "11: a comment after code",
    ], """
# a header
name: CI
steps:
  # a comment
  - run: make # after code
  - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
  - run: 'echo "a # b"'
  - name: Don't cache # after code
  - run: |
      # a shell comment
      echo "${{ github.ref }}#x" # after shell code
      cat <<EOF
      # not a comment
      EOF
body:
  - value: |
      ## A heading in the text of a form
      See issue #13 first.
  - url: https://example.org/#anchor
"""),
    ("sample.toml", ["1: a comment;", "6: a comment after code"], """
# What the file is for.
[package]
description = \"\"\"
# A heading in a text, not a comment
\"\"\"
name = "x # not a comment" # after code
literal = '''
# neither
'''
url = "https://example.org/#a"
"""),
    ("packaging/systemd/sample.service", ["1: a comment;", "4: a comment;"], """
# systemd user unit.
[Unit]
Description=Sample # part of the value, not a comment
; a comment
Wants=sample.target
"""),
    ("packaging/udev/70-sample.rules", ["1: a comment;"], """
# a comment
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0c70", TAG+="uaccess"
"""),
    ("packaging/sample.desktop", ["2: a comment;"], """
[Desktop Entry]
# a comment
Name=Coldplate #1
"""),
    ("packaging/sample/Containerfile", ["1: a comment;", "4: a comment;", "8: a comment after code"], """
# syntax=docker/dockerfile:1
FROM example.org/image:1
RUN <<EOF
# a line of the script, inside the heredoc
echo hi
EOF
RUN echo "#not" \\
    && true # after code
COPY <<EOF /etc/sample.conf
# data written to a file
EOF
ENV A=a#b
"""),
    ("sample/.gitignore", ["1: a comment;"], """
# build output
/target
\\#literal
"""),
    ("crates/coldplate-engine/src/spaced.rs", ["1: a doc comment", "2: a doc comment"], """
# [doc = "About"]
#! [doc = "About"]
fn a() {}
"""),
    ("crates/coldplate-engine/src/web/legacy.js", ["2: a comment after code", "4: 2 comment lines"], """
let i = 0;
i++ / 2; // after a postfix ++
const h = i-- / 2;
<!-- an HTML-like comment
--> and its closing form
while (i --> 0) {}
"""),
    ("crates/coldplate-engine/src/web/legacy.css", ["1: a comment;"], """
// not a comment in CSS, and it swallows the next rule
a { b: url(//host/x/*.png); }
"""),
    ("crates/coldplate-engine/src/web/bogus.html", [
        "2: a comment;", "3: a comment;", "4: a comment;", "5: a comment after code", "6: a comment after code",
        "8: a comment;",
    ], """
<!doctype html>
<! a bogus comment >
<? another ?>
</ and another>
<p style="color: red /* in a style */" one="a // b">a < b</p>
<p onclick="go() // in a handler">x</p>
<script>
<!-- an HTML-like comment in a script
</script>
"""),
    ("assets/subset.svg", ["2: a comment;"], """
<!DOCTYPE svg [
<!-- inside the internal subset -->
<!ENTITY a "b > c">
]>
<svg style="fill:#000;stroke:url(#a)"/>
"""),
    ("tools/more.sh", [
        "2: a comment after code", "3: a comment after code", "4: a `:` that carries text",
        "5: a heredoc fed to `:`", "11: a comment after code", "13: a comment;", "17: a comment after code",
        "21: a comment;", "22: a module docstring", "29: a comment after code",
    ], '''
#!/bin/bash
echo a;# after a semicolon
echo a |# after a pipe
: 'a no-op that carries text'
: <<'NOTE'
A block comment through a no-op.
NOTE
: "${A:=b}"
: > "$log"
x="a
b" # after a string over two lines
bash <<'EOF'
# in a script fed to bash
echo a
EOF
script="$(cat <<'EOF'
    echo a # in a script kept for later
EOF
)"
python3 - <<'EOF'
# in a script fed to Python
"""a docstring"""
EOF
y=$'it\\'s # quoted'
echo "$(printf '%s' "a # b")"
cat > x.conf <<EOF
# data written to a file
EOF
read -r z <<< "#x" # after a here-string
'''),
    ("tools/run.v2", ["2: a comment;"], """
#!/bin/sh
# a script whose suffix says nothing
"""),
    ("more.toml", ["1: a comment;", "2: a comment after code", "5: a comment after code"], """
#!not a shebang here
a = 1#no space needed
b = \"\"\"
text
\"\"\" # after a string over lines
c = 'C:\\\\'
"""),
    (".github/workflows/more.yml", [
        "1: a comment;", "3: a comment after code", "7: a comment;", "15: a comment after code",
        "17: a comment after code", "21: a comment;",
    ], """
#!not a shebang here
steps:
  - run: | # after the indicator
      echo a
  - run: |
      python3 - <<'EOF'
      # in a script fed to Python
      EOF
a: |2-
    # text
b:
  - |
    # text
c: "d
  # text" # after a string over lines
e: [
  f, # inside a flow
  "g # h",
]
i: ['j # k']
# l
"""),
    ("packaging/systemd/more.service", ["1: a comment;"], """
#!not a shebang here
[Unit]
"""),
    ("crates/coldplate-proto/testdata/sample.hex", ["1: a comment;"], """
# a recording of an OCTO
0011
"""),
    (".editorconfig", ["1: a comment;"], """
; a comment
root = true
"""),
    ("tools/bytes.py", ["3: a string used as a comment"], """
def run():
    value = 1
    b"a comment"
    return value
"""),
    ("tools/sample.py", [
        "2: a module docstring", "10: a docstring", "11: a comment after code", "12: a comment;",
        "13: a comment after code", "17: a docstring", "22: a string used as a comment",
        "23: a comment after code",
    ], '''
#!/usr/bin/env python3
"""Does a thing."""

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
    value = f"#{1}"
    "explains the next line"
    return value  # type: ignore
'''),
]


def self_test():
    failed = []
    for name, wanted, source in SAMPLES:
        source = source.lstrip("\n")
        kind = kind_of(name, source.split("\n", 1)[0])
        problems = check_text(name, source, kind)
        found = sorted((int(line), rest.strip()) for line, rest in (p.split(":", 2)[1:] for p in problems))
        found = [f"{line}: {rest}" for line, rest in found]
        if len(found) != len(wanted) or not all(got.startswith(want) for got, want in zip(found, wanted)):
            failed.append(f"{name} ({kind}): wanted {wanted}, found {found}")
    for line in failed:
        print(line, file=sys.stderr)
    if failed:
        return 1
    print(f"the self-test passed: {len(SAMPLES)} samples")
    return 0


def main():
    parser = argparse.ArgumentParser(
        description=(
            "Refuses every comment but two kinds: `// i18n:` notes for translators, right above the line "
            "with the text they explain, and `// SAFETY:` notes right above unsafe code. Command help is "
            "written as clap attributes, and a Python tool's help in argparse. It checks Rust, Slint, "
            "JavaScript, CSS, HTML, XML, SVG, SQL, Python, shell, TOML, YAML, systemd, udev, desktop, "
            "Containerfile and .gitignore files, and refuses a test in crates/coldplate-ui, as cargo test "
            "builds none there. Prints each problem and exits with 1."
        )
    )
    parser.add_argument("files", nargs="*", type=Path, help="check only these; left out, every file git knows or would add")
    parser.add_argument("--self-test", action="store_true", help="try the lint on samples and exit")
    arguments = parser.parse_args()
    if arguments.self_test:
        return self_test()

    problems = []
    checked = 0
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
            checked += 1
            problems.extend(found)
    for line in problems:
        print(line)
    if problems:
        print(f"{len(problems)} problem(s)", file=sys.stderr)
        return 1
    print(f"{checked} file(s): fine")
    return 0


if __name__ == "__main__":
    sys.exit(main())
