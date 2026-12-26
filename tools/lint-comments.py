#!/usr/bin/env python3
import argparse
import ast
import io
import re
import subprocess
import sys
import tokenize
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RULE = (
    "No comments. Two kinds stay, on lines of their own: `// i18n: …` right above the line with the text, and "
    "`// SAFETY: …` of at most three lines right above unsafe code. Command help is written as clap attributes, "
    'such as #[arg(help = "...")], and a Python tool\'s help in argparse.'
)
WINDOW_TEST = re.compile(r"^\s*(#!?\[(?:cfg.*\b|(?:\w+::)*)test\b.*)", re.M)

TEXT = r'"(?:\\[\s\S]|[^"\\])*"'
SHORT = r"'(?:\\.|[^'\\\n])*'"
NOTE = r"(?P<note>//.*|/\*[\s\S]*?(?:\*/|\Z)|#!?\[(?:doc|cfg_attr\([^\]]*\bdoc)\s*=.*)"
I18N = r"^[ \t]*(?:// i18n: \S.*\n[ \t]*)+(?!//)(?=.*(?<![\w.])tr[fnc]?(?:_static|_later)?\()"
SAFETY = (
    r"^[ \t]*// SAFETY: \S.*\n(?:[ \t]*//(?![/!]).*\n){0,2}"
    rf"(?=[ \t]*(?:#\[.*\][ \t]*\n?[ \t]*)*(?![ \t]|\n|//)(?:(?:[^\"\n]|{TEXT})*|(?:[^;{{}}/\"]|{TEXT})*)\bunsafe\b)"
)
REGEX = r"(?<=[\s(\[!])/(?![/*\s])(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\\n])+/"
MARKUP = r"(?P<note><!--[\s\S]*?-->|/\* [\s\S]*?\*/)"
HASHES = r"""\\.|"(?:\\.|[^"\\\n])*"|(?<!\w)'[^'\n]*'|(?<!\S)(?P<note>#(?!!).*)"""
TOML = rf"\"\"\"[\s\S]*?\"\"\"|'''[\s\S]*?'''|{HASHES}"
YAML = HASHES.replace("(?!!)", r"(?![!#\d])")
PATTERNS = {
    ".rs": rf"""{I18N}|{SAFETY}|\b[bc]?r(?P<ends>#*)"[\s\S]*?"(?P=ends)|{TEXT}|'(?:\\[^\n]+?|[^'\\\n])'|{NOTE}""",
    ".slint": rf"{I18N}|{TEXT}|{NOTE}",
    ".js": rf"{I18N}|{TEXT}|{SHORT}|`(?:\\[\s\S]|[^`\\])*`|{REGEX}|{NOTE}",
    ".css": rf"{TEXT}|{SHORT}|url\([^)]*\)|{NOTE}",
    ".sql": r"'[^']*'|(?P<note>--.*|/\*[\s\S]*?\*/)",
    **dict.fromkeys((".html", ".xml", ".svg"), MARKUP),
    **dict.fromkeys((".sh", ".service", ".rules", ".hex"), HASHES),
    **dict.fromkeys((".yml", ".yaml", ".desktop"), YAML),
    ".toml": TOML,
}


def python_notes(name, text):
    for token in tokenize.generate_tokens(io.StringIO(text).readline):
        if token.type == tokenize.COMMENT and not token.string.startswith("#!"):
            yield token.start[0], token.string
    for node in ast.walk(ast.parse(text, name)):
        if isinstance(node, ast.Expr) and isinstance(node.value, ast.Constant) and isinstance(node.value.value, str):
            yield node.lineno, f"a docstring: {node.value.value.strip()}"


def find(name, text, kind):
    if kind == ".py":
        yield from python_notes(name, text)
        return
    for found in re.finditer(PATTERNS[kind], text, re.M):
        if found["note"]:
            yield text.count("\n", 0, found.start("note")) + 1, found["note"]
    if name.startswith("crates/coldplate-ui/") and kind == ".rs":
        for found in WINDOW_TEST.finditer(text):
            problem = f"{found[1]} is a test cargo test never builds. Move it with its code to a crate without Slint."
            yield text.count("\n", 0, found.start(1)) + 1, problem


def notes(name):
    path = ROOT / name
    kind = path.suffix
    if path.is_symlink() or not path.is_file():
        return
    if kind != ".py" and kind not in PATTERNS:
        with path.open("rb") as file:
            shell = re.match(rb"#!.*sh\b", file.readline(200))
        if not shell and not path.name.startswith((".", "Containerfile")):
            return
        kind = ".sh"
    yield from find(name, path.read_text("utf-8", "strict" if kind == ".py" else "replace"), kind)


def self_test():
    for name, text, lines in [
        ("a.rs", "// a\nlet a = 1; // b\n/* c\n*/ let d = \"// e\"; let f = r#\"\" // g\"#; let h = '\"'; // i\n", [1, 2, 3, 4]),
        ("a.rs", "/// a\n//! b\n#[doc = \"c\"]\n#[cfg_attr(d, doc = \"e\")]\n", [1, 2, 3, 4]),
        ("a.rs", "// i18n: a\nlet b = tr(\"c\");\n// i18n: d\nlet e = 1;\n", [3]),
        ("a.rs", "// SAFETY: a\n// b\n// c\nunsafe { d() }\n// SAFETY: e\nf();\n", [5]),
        ("a.rs", "// SAFETY: a\n\nunsafe { b() }\n// SAFETY: c\nlet d = \"unsafe\";\n", [1, 4]),
        ("a.rs", "// SAFETY: a\n#[b]\nlet c = f(\"d\",\n    unsafe { e() });\n", []),
        ("a.rs", "// SAFETY: a\n// b\n// c\n// d\nunsafe { e() }\n", [1, 2, 3, 4]),
        ("a.rs", "#[test]\n", []),
        ("crates/coldplate-ui/src/a.rs", "#[cfg(test)]\nmod a {\n    #[test]\n", [1, 3]),
        ("a.slint", "// i18n: a\ntext: @tr(\"b // c\"); // d\n", [2]),
        ("a.js", "// i18n: a\ntr(\"b\");\nc = 'd // e' + `// f` + /[/]\\/g/; // h\n", [3]),
        ("a.css", "a { b: url(//c); d: \"/* e */\"; } /* f */\n", [1]),
        ("a.html", "<a href='https://b'>\n<!-- c -->\n", [2]),
        ("a.sh", "#!/bin/sh\necho \"# a\" '# b' $# c#d\n# e\n", [3]),
        ("a.yml", "a: it's # b\nc: '# d'\n", [1]),
        ("a.toml", "a = \"# b\" # c\nd = \"\"\"\n# e\n\"\"\"\n", [1]),
        ("a.py", "#!/usr/bin/env python3\na = '# b'\ndef c():\n    \"\"\"d\"\"\"\n    return 1  # e\n", [4, 5]),
    ]:
        found = [line for line, _ in sorted(find(name, text, Path(name).suffix))]
        if found != lines:
            sys.exit(f"{name}: comments found on lines {found}, not {lines}, in\n{text}")
    print("the samples are read as expected")


def main():
    parser = argparse.ArgumentParser(description=f"Prints each comment in the files git knows or would add. {RULE}")
    parser.add_argument("--self-test", action="store_true", help="read built-in samples and exit")
    if parser.parse_args().self_test:
        return self_test()
    command = ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"]
    names = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=True).stdout.split("\0")
    problems = [
        f"{name}:{line}: {note.splitlines()[0]}" for name in names if name for line, note in sorted(notes(name))
    ]
    if problems:
        sys.exit("\n".join([*problems, f"{len(problems)} problem(s). {RULE}"]))


if __name__ == "__main__":
    main()
