#!/usr/bin/env python3
import argparse
import os
import re
import subprocess
import sys
import tempfile
import textwrap
import tomllib
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
TOOL = "tools/lint-writes.py"
NOT_DEVICE_WRITES = {"std::thread::spawn"}
CONFIG_NAMES = {"clippy.toml", ".clippy.toml"}
SETTING_PLACES = (".github/", "tools/", ".cargo/")
CRATE_ROOTS = {"lib.rs", "main.rs"}
GATE = "#[cfg(clippy)]"

IDENT = r"[A-Za-z_][A-Za-z0-9_]*"
PATH = rf"{IDENT}(?:::{IDENT})*"
REFERENCE = re.compile(
    rf"(?:<(?:dyn )?(?P<owner>{PATH})>::(?P<method>{IDENT})|(?P<function>{IDENT}(?:::{IDENT})+))(?: as .+)?",
    re.S,
)
INVOCATION = re.compile(r"(?<![\w$])refused!\s*\(")
DEFINITION = re.compile(r"macro_rules!\s*refused\s*\{")
BLOCK = re.compile(r"^[ \t]*const _: fn\(\) = \|\| \{[ \t]*$", re.M)
EXPECT = re.compile(r"#\[expect\(\s*clippy::disallowed_methods\s*,\s*reason\s*=\s*\"[^\"]+\"\s*\)\]\s*let _ = \$\w+;")


class Unreadable(Exception):
    pass


def known_files(root):
    command = ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"]
    try:
        listed = subprocess.run(command, cwd=root, capture_output=True, text=True, check=True)
    except (OSError, subprocess.CalledProcessError) as error:
        raise Unreadable(f"git cannot list the files: {getattr(error, 'stderr', '') or error}".strip()) from None
    return sorted({name for name in listed.stdout.split("\0") if name and os.path.lexists(root / name)})


def read(root, name):
    try:
        return (root / name).read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as error:
        raise Unreadable(f"{name}: cannot be read: {error}") from None


def line_of(text, at):
    return text.count("\n", 0, at) + 1


def listed_paths(root):
    try:
        config = tomllib.loads(read(root, "clippy.toml"))
    except tomllib.TOMLDecodeError as error:
        raise Unreadable(f"clippy.toml: cannot be parsed: {error}") from None
    entries = config.get("disallowed-methods")
    if not isinstance(entries, list) or not entries:
        raise Unreadable("clippy.toml: lists no disallowed-methods")
    paths = []
    for number, entry in enumerate(entries, start=1):
        path = entry.get("path") if isinstance(entry, dict) else entry
        if not isinstance(path, str) or not path.strip():
            raise Unreadable(f"clippy.toml: disallowed-methods entry {number} has no path")
        paths.append(path)
    return paths


def closing(text, at, opening, close):
    depth = 0
    for index in range(at, len(text)):
        if text[index] == opening:
            depth += 1
        elif text[index] == close:
            depth -= 1
            if depth == 0:
                return index
    return None


def crate_of(root, name, names):
    parts = PurePosixPath(name).parts
    manifest = f"{parts[0]}/{parts[1]}/Cargo.toml"
    if manifest not in names:
        raise Unreadable(f"{name}: no {manifest} names its crate")
    try:
        package = tomllib.loads(read(root, manifest))["package"]["name"]
    except (tomllib.TOMLDecodeError, KeyError, TypeError) as error:
        raise Unreadable(f"{manifest}: no package name: {error}") from None
    return package.replace("-", "_")


def attributes_above(text, at):
    rows = text[:at].split("\n")[:-1]
    found = []
    while rows and rows[-1].strip().startswith("#["):
        found.append(rows.pop().strip())
    return found


def other_gates(attributes):
    return [row for row in attributes if row.startswith("#[cfg") and row != GATE]


def module_problems(name, names, texts):
    path = PurePosixPath(name)
    if path.parent.name == "src" and path.name in CRATE_ROOTS:
        return []
    stem = path.parent.name if path.name == "mod.rs" else path.stem
    folder = path.parent.parent if path.name == "mod.rs" else path.parent
    if folder.name == "src":
        parents = [str(folder / root) for root in sorted(CRATE_ROOTS)]
    else:
        parents = [f"{folder}.rs", str(folder / "mod.rs")]
    declaration = re.compile(rf"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+{stem}[ \t]*;", re.M)
    for parent in parents:
        if parent not in names:
            continue
        text = texts(parent)
        match = declaration.search(text)
        if not match:
            continue
        gates = other_gates(attributes_above(text, match.start()))
        if gates:
            return [f"{parent}:{line_of(text, match.start())}: {name} is compiled only under {gates[0]}; use {GATE} or none"]
        return module_problems(parent, names, texts)
    return [f"{name}: no module declares this file, so Clippy never reads its references"]


def read_references(root, names):
    cache = {}

    def texts(name):
        if name not in cache:
            cache[name] = read(root, name)
        return cache[name]

    references, problems, macros = [], [], {}
    for name in names:
        if not (name.startswith("crates/") and name.endswith(".rs")) or len(PurePosixPath(name).parts) < 4:
            continue
        text = texts(name)
        found = list(INVOCATION.finditer(text))
        definitions = list(DEFINITION.finditer(text))
        if not found and not definitions:
            continue
        crate = crate_of(root, name, names)
        for definition in definitions:
            end = closing(text, definition.end() - 1, "{", "}")
            body = text[definition.end() : end] if end is not None else ""
            macros.setdefault(crate, []).append((name, line_of(text, definition.start()), bool(EXPECT.search(body)) and "allow(" not in body))
        if not found:
            continue
        blocks = []
        for block in BLOCK.finditer(text):
            end = closing(text, block.end() - 1, "{", "}")
            if end is None or not text[end + 1 :].startswith(";"):
                raise Unreadable(f"{name}:{line_of(text, block.start())}: the const _ block does not close with }};")
            blocks.append((block.start(), end))
            gates = other_gates(attributes_above(text, block.start()))
            if gates:
                problems.append(f"{name}:{line_of(text, block.start())}: the block is compiled only under {gates[0]}; use {GATE} or none")
        problems.extend(module_problems(name, names, texts))
        for invocation in found:
            line = line_of(text, invocation.start())
            end = closing(text, invocation.end() - 1, "(", ")")
            if end is None or not text[end + 1 :].lstrip().startswith(";"):
                raise Unreadable(f"{name}:{line}: cannot read the reference: refused!( does not close with );")
            inner = " ".join(text[invocation.end() : end].split())
            match = REFERENCE.fullmatch(inner)
            if not match:
                raise Unreadable(f"{name}:{line}: cannot read the reference {inner!r}; write <Type>::method or a::function")
            path = f"{match['owner']}::{match['method']}" if match["owner"] else match["function"]
            first = path.split("::", 1)[0]
            if first in {"self", "super", "Self"} or (first != "crate" and path.count("::") < 2):
                raise Unreadable(f"{name}:{line}: cannot read the reference {inner!r}; start it with crate:: or a crate's name")
            if first == "crate":
                path = crate + path[len("crate") :]
            if not any(start < invocation.start() < end for start, end in blocks):
                problems.append(f"{name}:{line}: {path} is named outside a `const _: fn() = || {{ … }};` block")
            references.append((path, f"{name}:{line}", crate))
    for crate in sorted({crate for _, _, crate in references}):
        defined = macros.get(crate, [])
        if len(defined) != 1:
            problems.append(f"{crate}: {len(defined)} refused! macros; define one")
        elif not defined[0][2]:
            name, line, _ = defined[0]
            problems.append(f"{name}:{line}: the refused! macro does not mark its `let _ = $write;` with #[expect(clippy::disallowed_methods, reason = \"…\")]")
    return references, problems


def check(root):
    names = known_files(root)
    if "clippy.toml" not in names:
        raise Unreadable("clippy.toml: missing at the root")
    paths = listed_paths(root)
    problems = []

    for path in sorted(set(paths)):
        if paths.count(path) > 1:
            problems.append(f"clippy.toml: {path} is listed {paths.count(path)} times")
    for path in sorted(NOT_DEVICE_WRITES - set(paths)):
        problems.append(f"{TOOL}: allows {path}, which clippy.toml does not list")

    for name in names:
        if PurePosixPath(name).name in CONFIG_NAMES and name != "clippy.toml":
            problems.append(f"{name}: Clippy would read this instead of the root clippy.toml; remove it")
    for name in names:
        if name.startswith(SETTING_PLACES) and name != TOOL and os.path.isfile(root / name):
            try:
                rows = (root / name).read_text(encoding="utf-8").split("\n")
            except (OSError, UnicodeDecodeError):
                continue
            for number, row in enumerate(rows, start=1):
                if "CLIPPY_CONF_DIR" in row:
                    problems.append(f"{name}:{number}: sets CLIPPY_CONF_DIR, so Clippy would read another list")

    writes = [path for path in paths if path not in NOT_DEVICE_WRITES]
    if not writes:
        raise Unreadable("clippy.toml: lists no device write")
    references, found = read_references(root, names)
    if not references:
        raise Unreadable("crates/: no refused!(…) reference names a write")
    problems.extend(found)
    places = {}
    for path, place, _ in references:
        places.setdefault(path, []).append(place)
    for path in sorted(set(writes)):
        if path not in places:
            problems.append(f"clippy.toml: {path} is named by no refused!(…) reference; add one")
        elif len(places[path]) > 1:
            problems.append(f"{', '.join(places[path])}: {path} is named {len(places[path])} times; name it once")
    for path, place, _ in references:
        if path not in writes:
            problems.append(f"{place}: {path} is not a device write listed in clippy.toml")
    return problems, len(set(writes))


ENTRY = '    {{ path = "{}", reason = "a device write: only where marked with #[expect] (docs/architecture.md)" }},'
MACRO = """macro_rules! refused {
    ($write:expr) => {
        #[expect(
            clippy::disallowed_methods,
            reason = "names a listed write, so an entry that names nothing fails"
        )]
        let _ = $write;
    };
}
"""
SAMPLE = {
    "clippy.toml": "\n".join([
        "disallowed-methods = [",
        '    { path = "std::thread::spawn", reason = "a thread that cannot start panics" },',
        ENTRY.format("device::Dev::write"),
        ENTRY.format("engine::session::Port::save"),
        ENTRY.format("tool::out::restore"),
        "]",
        "",
    ]),
    "crates/engine/Cargo.toml": '[package]\nname = "engine"\n',
    "crates/engine/src/lib.rs": "pub mod session;\n#[cfg(clippy)]\nmod refused_writes;\n",
    "crates/engine/src/session.rs": "pub trait Port {\n    fn save(&mut self);\n}\n",
    "crates/engine/src/refused_writes.rs": MACRO + textwrap.dedent("""
        const _: fn() = || {
            refused!(<device::Dev>::write);
            refused!(<dyn crate::session::Port>::save);
        };
    """),
    "crates/tool-cli/Cargo.toml": '[package]\nname = "tool"\n',
    "crates/tool-cli/src/main.rs": "mod out;\n",
    "crates/tool-cli/src/out.rs": "fn restore(port: &mut impl Copy) {}\n#[cfg(clippy)]\nmod refused_writes;\n",
    "crates/tool-cli/src/out/refused_writes.rs": MACRO + textwrap.dedent("""
        const _: fn() = || {
            refused!(
                crate::out::restore
                    as fn(&mut u8) -> _
            );
        };
    """),
    ".github/workflows/ci.yml": "jobs:\n  clippy:\n    steps:\n      - run: cargo clippy\n",
    "tools/check.sh": "#!/bin/sh\ncargo clippy\n",
}


def before_end(row):
    return lambda text: text[: text.rindex("};")] + f"    {row}\n" + text[text.rindex("};") :]


SPAWN = '    { path = "std::thread::spawn", reason = "a thread that cannot start panics" },\n'
CASES = [
    ("a clean tree", {}, 0, ["3 listed write(s), each named once"]),
    ("a doubled entry", {"clippy.toml": lambda text: text.replace("]\n", ENTRY.format("device::Dev::write") + "\n]\n")}, 1,
     ["clippy.toml: device::Dev::write is listed 2 times"]),
    ("a misspelt entry", {"clippy.toml": lambda text: text.replace("Dev::write", "Dev::writ")}, 1,
     ["clippy.toml: device::Dev::writ is named by no", "crates/engine/src/refused_writes.rs:12: device::Dev::write is not a device write listed"]),
    ("a removed entry", {"clippy.toml": lambda text: text.replace(ENTRY.format("tool::out::restore") + "\n", "")}, 1,
     ["crates/tool-cli/src/out/refused_writes.rs:12: tool::out::restore is not a device write listed"]),
    ("a removed reference", {"crates/engine/src/refused_writes.rs": lambda text: text.replace("    refused!(<device::Dev>::write);\n", "")}, 1,
     ["clippy.toml: device::Dev::write is named by no"]),
    ("a doubled reference", {"crates/engine/src/refused_writes.rs": before_end("refused!(<device::Dev>::write);")}, 1,
     ["crates/engine/src/refused_writes.rs:12, crates/engine/src/refused_writes.rs:14: device::Dev::write is named 2 times"]),
    ("a reference to a write not listed", {"crates/engine/src/refused_writes.rs": before_end("refused!(<device::Dev>::read);")}, 1,
     ["crates/engine/src/refused_writes.rs:14: device::Dev::read is not a device write listed"]),
    ("a clippy.toml in a crate", {"crates/tool-cli/clippy.toml": "msrv = \"1.0\"\n"}, 1,
     ["crates/tool-cli/clippy.toml: Clippy would read this instead"]),
    ("a .clippy.toml at the root", {".clippy.toml": "msrv = \"1.0\"\n"}, 1, [".clippy.toml: Clippy would read this instead"]),
    ("CLIPPY_CONF_DIR in a workflow", {".github/workflows/ci.yml": lambda text: text + "        env:\n          CLIPPY_CONF_DIR: crates\n"}, 1,
     [".github/workflows/ci.yml:6: sets CLIPPY_CONF_DIR"]),
    ("CLIPPY_CONF_DIR in a tool", {"tools/check.sh": lambda text: text.replace("cargo", "CLIPPY_CONF_DIR=x cargo")}, 1,
     ["tools/check.sh:2: sets CLIPPY_CONF_DIR"]),
    ("spawn no longer listed", {"clippy.toml": lambda text: text.replace(SPAWN, "")}, 1,
     [f"{TOOL}: allows std::thread::spawn, which clippy.toml does not list"]),
    ("spawn named as a device write", {"crates/engine/src/refused_writes.rs": before_end("refused!(std::thread::spawn);")}, 1,
     ["crates/engine/src/refused_writes.rs:14: std::thread::spawn is not a device write listed"]),
    ("a reference outside the block", {"crates/engine/src/refused_writes.rs": lambda text: text + "fn f() {\n    refused!(<device::Dev>::write);\n}\n"}, 1,
     ["crates/engine/src/refused_writes.rs:16: device::Dev::write is named outside", "is named 2 times"]),
    ("a block under another cfg", {"crates/engine/src/refused_writes.rs": lambda text: text.replace("const _", "#[cfg(test)]\nconst _")}, 1,
     ["crates/engine/src/refused_writes.rs:12: the block is compiled only under #[cfg(test)]"]),
    ("a module under another cfg", {"crates/tool-cli/src/main.rs": "#[cfg(test)]\nmod out;\n"}, 1,
     ["crates/tool-cli/src/main.rs:2: crates/tool-cli/src/out.rs is compiled only under #[cfg(test)]"]),
    ("a module nobody declares", {"crates/engine/src/lib.rs": "pub mod session;\n"}, 1,
     ["crates/engine/src/refused_writes.rs: no module declares this file"]),
    ("a macro without the expectation", {"crates/engine/src/refused_writes.rs": lambda text: text.replace("expect(", "allow(")}, 1,
     ["crates/engine/src/refused_writes.rs:1: the refused! macro does not mark"]),
    ("a crate without the macro", {"crates/engine/src/refused_writes.rs": lambda text: text.replace("macro_rules! refused", "macro_rules! named")}, 1,
     ["engine: 0 refused! macros"]),
    ("an unparsable clippy.toml", {"clippy.toml": "disallowed-methods = [\n"}, 2, ["clippy.toml: cannot be parsed"]),
    ("a clippy.toml without entries", {"clippy.toml": "disallowed-methods = []\n"}, 2, ["clippy.toml: lists no disallowed-methods"]),
    ("only spawn listed", {"clippy.toml": "disallowed-methods = [\n" + SPAWN + "]\n"}, 2, ["clippy.toml: lists no device write"]),
    ("no clippy.toml", {"clippy.toml": None}, 2, ["clippy.toml: missing at the root"]),
    ("no references", {"crates/engine/src/refused_writes.rs": None, "crates/tool-cli/src/out/refused_writes.rs": None}, 2,
     ["crates/: no refused!(…) reference"]),
    ("an unclosed reference", {"crates/engine/src/refused_writes.rs": lambda text: text.replace("write);", "write;")}, 2,
     ["crates/engine/src/refused_writes.rs:12: cannot read the reference"]),
    ("a reference by a short name", {"crates/engine/src/refused_writes.rs": lambda text: text.replace("dyn crate::session::Port", "dyn Port")}, 2,
     ["crates/engine/src/refused_writes.rs:13: cannot read the reference '<dyn Port>::save'"]),
]


def run(root):
    try:
        problems, count = check(root)
    except Unreadable as error:
        return 2, [f"lint-writes: {error}"]
    if problems:
        return 1, problems
    return 0, [f"{count} listed write(s), each named once: fine"]


def self_test():
    failed = []
    for title, changes, wanted_status, wanted in CASES:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            subprocess.run(["git", "init", "-q", str(root)], check=True, capture_output=True)
            files = dict(SAMPLE)
            for name, change in changes.items():
                files[name] = change(files[name]) if callable(change) else change
            for name, text in files.items():
                if text is not None:
                    (root / name).parent.mkdir(parents=True, exist_ok=True)
                    (root / name).write_text(text, encoding="utf-8")
            status, lines = run(root)
            missing = [want for want in wanted if not any(want in line for line in lines)]
            if status != wanted_status or missing:
                failed.append(f"{title}: wanted exit {wanted_status} with {missing or wanted}, found exit {status}: {lines}")
            elif wanted_status == 1 and len(lines) != len(wanted):
                failed.append(f"{title}: wanted {len(wanted)} problem(s), found {lines}")
    for line in failed:
        print(line, file=sys.stderr)
    if failed:
        return 1
    print(f"the self-test passed: {len(CASES)} trees")
    return 0


def main():
    parser = argparse.ArgumentParser(
        description=(
            "Keeps clippy.toml's list of device writes and the refused!(…) references in crates/ in step. "
            "Each listed write must be named by exactly one reference, and each reference must name a listed "
            "write; the refused! macro marks each with #[expect(clippy::disallowed_methods)], so Clippy fails "
            "on an entry that names no function. std::thread::spawn is listed for another reason and needs no "
            "reference. It also refuses a doubled entry, any other clippy.toml or .clippy.toml git knows or "
            "would add, and CLIPPY_CONF_DIR in .github/, tools/ or .cargo/, since Clippy would then read "
            "another list. Prints each problem and exits with 1; exits with 2 if it cannot read the list or "
            "the references, or finds none."
        )
    )
    parser.add_argument("--self-test", action="store_true", help="try the lint on made-up trees and exit")
    arguments = parser.parse_args()
    if arguments.self_test:
        return self_test()
    status, lines = run(ROOT)
    for line in lines:
        print(line, file=sys.stderr if status == 2 else sys.stdout)
    if status == 1:
        print(f"{len(lines)} problem(s)", file=sys.stderr)
    return status


if __name__ == "__main__":
    sys.exit(main())
