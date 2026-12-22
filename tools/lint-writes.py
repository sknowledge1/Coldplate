#!/usr/bin/env python3
import argparse
import fnmatch
import os
import re
import subprocess
import sys
import tempfile
import textwrap
from pathlib import Path, PurePosixPath

try:
    import tomllib
except ModuleNotFoundError:
    print("lint-writes: needs Python 3.11 or later", file=sys.stderr)
    sys.exit(2)

ROOT = Path(__file__).resolve().parent.parent
TOOL = "tools/lint-writes.py"
NOT_DEVICE_WRITES = {"std::thread::spawn"}
CONFIG_NAMES = ("clippy.toml", ".clippy.toml")
SETTING_PLACES = (".github/", "tools/", ".cargo/")
HIDDEN = "a write that names nothing would pass Clippy"
LINT = r"(unfulfilled[-_]lint[-_]expectations|warnings)(?![\w-])"
SETTINGS = (
    (re.compile(r"(?<![{\w])CLIPPY_CONF_DIR[\"'\]]*\s*[=:]"), "sets CLIPPY_CONF_DIR, so Clippy would read another list; remove it"),
    (re.compile(r"--cap-lints\b"), f"caps lints, so {HIDDEN}; remove --cap-lints"),
    (re.compile(rf"(?<![\w-])(?:-A|--allow)[\s=\"',]*{LINT}"), f"allows {{}}, so {HIDDEN}; remove it"),
    (re.compile(rf"(?<![\w-]){LINT}[\"']?\s*=\s*(?:\{{[^}}]*)?[\"']allow[\"']"), f"allows {{}}, so {HIDDEN}; remove it"),
)
CRATE_ROOTS = ("lib.rs", "main.rs")
REFERENCES = "refused_writes"
GATE = "#[cfg(clippy)]"
GATING = {"cfg", "path"}
GATING_PAYLOAD = re.compile(r"(?:^|,)(?:cfg|cfg_attr|path)\b")

IDENT = r"[A-Za-z_][A-Za-z0-9_]*"
PATH = rf"{IDENT}(?:::{IDENT})*"
REFERENCE = re.compile(
    rf"(?:<(?:dyn )?(?P<owner>{PATH})>::(?P<method>{IDENT})|(?P<function>{IDENT}(?:::{IDENT})+))(?: as .+)?"
)
INVOCATION = re.compile(r"(?<![\w$])(?:r#)?refused\s*!(?=\s*[(\[{])")
CALL = re.compile(r"refused\s*!\s*\(")
DEFINITION = re.compile(r"\bmacro_rules\s*!\s*(?:r#)?refused\b")
DEFINITION_ITEM = re.compile(r"macro_rules\s*!\s*refused\s*\{")
ALIAS = re.compile(r"\b(?:as|macro)\s+(?:r#)?refused\b")
SILENCER = re.compile(r"\b(allow|expect)\s*\([^)\]]*?\b(unfulfilled_lint_expectations|warnings)\b")
EXPORT = re.compile(r"pub\s*\(\s*crate\s*\)\s*use\s+refused\s*;")
IMPORT = re.compile(rf"use\s+crate\s*::\s*{REFERENCES}\s*::\s*refused\s*;")
BLOCK = re.compile(r"\bconst\s+_\s*:\s*fn\s*\(\s*\)\s*=\s*\|\|\s*\{")
CANONICAL = re.compile(
    r'macro_rules!refused\{\(\$(\w+):expr\)=>\{#\[expect\(clippy::disallowed_methods,reason="[^"\\]+"\)\]let_=\$\1;\};?\}'
)
DECLARATION = r"(?<![\w])(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+(?:r#)?{}\s*;"
INNER = re.compile(r"#\s*!\s*\[")
RAW = re.compile(r'(?<![\w])[bc]?r(#*)"')
CHAR = re.compile(r"'(?:[^'\\\n]|\\(?:u\{[0-9A-Fa-f]{1,6}\}|x[0-9A-Fa-f]{2}|.))'")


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


def skip(text, at, end=None):
    end = len(text) if end is None else end
    while at < end and text[at].isspace():
        at += 1
    return at


def mask(text):
    out, at, size = list(text), 0, len(text)

    def blank(start, end, keep=""):
        for index in range(start, end):
            if out[index] != "\n":
                out[index] = " "
        if keep:
            out[start] = out[end - 1] = keep

    while at < size:
        if text.startswith("//", at):
            end = text.find("\n", at)
            end = size if end < 0 else end
            blank(at, end)
        elif text.startswith("/*", at):
            depth, end = 1, at + 2
            while end < size and depth:
                if text.startswith("/*", end):
                    depth, end = depth + 1, end + 2
                elif text.startswith("*/", end):
                    depth, end = depth - 1, end + 2
                else:
                    end += 1
            blank(at, end)
        elif raw := RAW.match(text, at):
            close = text.find('"' + raw[1], raw.end())
            end = size if close < 0 else close + 1 + len(raw[1])
            blank(at, end, '"')
        elif text[at] == '"':
            end = at + 1
            while end < size and text[end] != '"':
                end += 2 if text[end] == "\\" else 1
            end = min(end + 1, size)
            blank(at, end, '"')
        elif text[at] == "'" and (char := CHAR.match(text, at)):
            end = char.end()
            blank(at, end, "'")
        else:
            end = at + 1
        at = end
    return "".join(out)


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


def opening(text, at, opening, close):
    depth = 0
    for index in range(at, -1, -1):
        if text[index] == close:
            depth += 1
        elif text[index] == opening:
            depth -= 1
            if depth == 0:
                return index
    return None


def depth_at(masked, at):
    return sum(masked.count(sign, 0, at) for sign in "{([") - sum(masked.count(sign, 0, at) for sign in "})]")


def attributes_before(masked, at, text):
    found = []
    while True:
        end = at
        while end > 0 and masked[end - 1].isspace():
            end -= 1
        if end == 0 or masked[end - 1] != "]":
            return found
        start = opening(masked, end - 1, "[", "]")
        if start is None:
            return found
        hash_at = start
        while hash_at > 0 and masked[hash_at - 1].isspace():
            hash_at -= 1
        if hash_at == 0 or masked[hash_at - 1] != "#":
            return found
        found.append("".join(text[hash_at - 1 : end].split()))
        at = hash_at - 1


def attribute_name(attribute):
    match = re.match(r"#!?\[(\w+)", attribute)
    return match[1] if match else ""


def payload(attribute):
    depth = 0
    for index, char in enumerate(attribute):
        depth += (char in "([") - (char in ")]")
        if char == "," and depth == 2:
            return attribute[index + 1 :]
    return ""


def gating(attribute):
    if attribute_name(attribute) == "cfg_attr":
        return bool(GATING_PAYLOAD.search(payload(attribute)))
    return attribute_name(attribute) in GATING and attribute.replace("#![", "#[") != GATE


def workspace_members(root, names):
    try:
        workspace = tomllib.loads(read(root, "Cargo.toml")).get("workspace", {})
        members, excluded = workspace.get("members", []), {str(PurePosixPath(path)) for path in workspace.get("exclude", [])}
    except (tomllib.TOMLDecodeError, AttributeError, TypeError) as error:
        raise Unreadable(f"Cargo.toml: cannot read [workspace]: {error}") from None
    folders = {PurePosixPath(name).parent for name in names if PurePosixPath(name).name == "Cargo.toml"}
    return {
        str(folder)
        for folder in folders
        if str(folder) not in excluded
        and any(
            len(folder.parts) == len(PurePosixPath(pattern).parts)
            and all(fnmatch.fnmatchcase(part, glob) for part, glob in zip(folder.parts, PurePosixPath(pattern).parts))
            for pattern in members
        )
    }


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


def module_of(path):
    return path.parent.name if path.name == "mod.rs" else path.stem


def module_problems(name, names, masks, texts, members):
    masked, original = masks(name), texts(name)
    problems = []
    for inner in INNER.finditer(masked):
        end = closing(masked, inner.end() - 1, "[", "]")
        attribute = "".join(original[inner.start() : (len(masked) if end is None else end + 1)].split())
        if gating(attribute) and not depth_at(masked, inner.start()):
            problems.append(f"{name}:{line_of(masked, inner.start())}: the file is compiled only under {attribute}; remove it")
    path = PurePosixPath(name)
    if len(path.parts) == 4 and path.parts[2] == "src" and path.name in CRATE_ROOTS:
        if str(path.parent.parent) not in members:
            problems.append(f"{name}:1: Cargo.toml's [workspace] does not build {path.parent.parent}; add it to members or move the references")
        return problems
    folder = path.parent.parent if path.name == "mod.rs" else path.parent
    if len(folder.parts) == 3 and folder.name == "src":
        parents = [str(folder / root) for root in CRATE_ROOTS]
    else:
        parents = [f"{folder}.rs", str(folder / "mod.rs")]
    declaration = re.compile(DECLARATION.format(re.escape(module_of(path))))
    for parent in parents:
        if parent not in names:
            continue
        text = masks(parent)
        found = list(declaration.finditer(text))
        if not found:
            continue
        top = [match for match in found if depth_at(text, match.start()) == 0]
        if not top:
            line = line_of(text, found[0].start())
            return problems + [f"{parent}:{line}: {name} is declared inside another item; declare it at the top of the file"]
        for match in top:
            for attribute in attributes_before(text, match.start(), texts(parent)):
                if gating(attribute):
                    line = line_of(text, match.start())
                    problems.append(f"{parent}:{line}: {name} is declared under {attribute}; use {GATE} or nothing")
        return problems + module_problems(parent, names, masks, texts, members)
    return problems + [f"{name}:1: no module declares this file, so Clippy never reads it; declare it with `mod`, or move the references"]


def layout_problems(name, masked):
    at = 0
    while True:
        at = skip(masked, at)
        if at >= len(masked):
            return []
        if item := DEFINITION_ITEM.match(masked, at) or BLOCK.match(masked, at):
            end = closing(masked, item.end() - 1, "{", "}")
            if end is None:
                raise Unreadable(f"{name}:{line_of(masked, at)}: an item does not close")
            at = end + 1
            if item.re is BLOCK:
                at = skip(masked, at) + 1
            continue
        if item := EXPORT.match(masked, at):
            at = item.end()
            continue
        if INNER.match(masked, at) and (end := closing(masked, at, "[", "]")) is not None:
            at = end + 1
            continue
        return [
            f"{name}:{line_of(masked, at)}: a {REFERENCES} file holds only the refused! macro, "
            "`pub(crate) use refused;` and `const _: fn() = || { … };` blocks; move this out"
        ]


def resolve(name, line, inner, crate):
    match = REFERENCE.fullmatch(inner)
    if not match:
        raise Unreadable(f"{name}:{line}: cannot read the reference {inner!r}; write <Type>::method or a::function")
    path = f"{match['owner']}::{match['method']}" if match["owner"] else match["function"]
    first = path.split("::", 1)[0]
    if first in {"self", "super", "Self"} or (first != "crate" and path.count("::") < 2):
        raise Unreadable(f"{name}:{line}: cannot read the reference {inner!r}; start it with crate:: or a crate's name")
    return crate + path[len("crate") :] if first == "crate" else path


def statement_end(masked, at, end):
    depth = 0
    for index in range(at, end):
        depth += (masked[index] in "([{") - (masked[index] in ")]}")
        if masked[index] == ";" and depth <= 0:
            return index + 1
    return end


def reference_at(name, masked, call, end, crate):
    line = line_of(masked, call.start())
    close = closing(masked, call.end() - 1, "(", ")")
    if close is None or close > end:
        raise Unreadable(f"{name}:{line}: cannot read the reference: refused!( does not close")
    inner = " ".join(masked[call.end() : close].split())
    return (resolve(name, line, inner, crate), f"{name}:{line}", crate), close + 1


def block_references(name, masked, start, end, crate, dedicated):
    references, problems, at = [], [], skip(masked, start, end)
    if not dedicated and not IMPORT.match(masked, at, end):
        problems.append(f"{name}:{line_of(masked, at)}: the block does not begin with `use crate::{REFERENCES}::refused;`; add it first")
    while (at := skip(masked, at, end)) < end:
        line = line_of(masked, at)
        if use := IMPORT.match(masked, at, end):
            at = use.end()
        elif call := CALL.match(masked, at, end):
            reference, at = reference_at(name, masked, call, end, crate)
            references.append(reference)
            at = skip(masked, at, end)
            if masked[at : at + 1] == ";":
                at += 1
            else:
                problems.append(f"{name}:{line}: the reference has no ; after it; add one")
        else:
            stop = statement_end(masked, at, end)
            for call in CALL.finditer(masked, at, stop):
                references.append(reference_at(name, masked, call, stop, crate)[0])
            problems.append(f"{name}:{line}: the block holds more than refused!(…); and `use crate::{REFERENCES}::refused;`; move this out")
            at = stop
    return references, problems


def read_references(root, names, members):
    cache = {}

    def texts(name):
        if name not in cache:
            cache[name] = read(root, name)
        return cache[name]

    def masks(name):
        if (name, mask) not in cache:
            cache[name, mask] = mask(texts(name))
        return cache[name, mask]

    references, problems, macros = [], [], {}
    for name in names:
        path = PurePosixPath(name)
        if not (name.startswith("crates/") and name.endswith(".rs")) or len(path.parts) < 4:
            continue
        masked = masks(name)
        for match in SILENCER.finditer(masked):
            problems.append(f"{name}:{line_of(masked, match.start())}: {match[1]}s {match[2]}, so {HIDDEN}; remove {match[2]} there")
        for match in ALIAS.finditer(masked):
            problems.append(f"{name}:{line_of(masked, match.start())}: names something else refused; rename it, as only the macro may be")
        definitions = list(DEFINITION.finditer(masked))
        found = list(INVOCATION.finditer(masked))
        if not found and not definitions:
            continue
        crate = crate_of(root, name, names)
        dedicated = module_of(path) == REFERENCES
        if dedicated:
            problems.extend(layout_problems(name, masked))
        text = texts(name)
        for definition in definitions:
            line = line_of(masked, definition.start())
            if not dedicated:
                problems.append(f"{name}:{line}: the refused! macro is defined outside a {REFERENCES} file; remove it")
                continue
            delimiter = re.compile(r"[{(\[]").search(masked, definition.end())
            end = closing(masked, delimiter.start(), delimiter[0], {"{": "}", "(": ")", "[": "]"}[delimiter[0]]) if delimiter else None
            if end is None:
                raise Unreadable(f"{name}:{line}: the refused! macro does not close")
            canonical = bool(CANONICAL.fullmatch("".join(text[definition.start() : end + 1].split())))
            macros.setdefault(crate, []).append((f"{name}:{line}", canonical))
        spans = []
        for block in BLOCK.finditer(masked):
            line = line_of(masked, block.start())
            end = closing(masked, block.end() - 1, "{", "}")
            if end is None or masked[skip(masked, end + 1) : skip(masked, end + 1) + 1] != ";":
                raise Unreadable(f"{name}:{line}: the const _ block does not close with }};")
            spans.append((block.start(), end))
            if depth_at(masked, block.start()):
                problems.append(f"{name}:{line}: the block sits inside another item; move it to the top of the file")
            for attribute in [] if dedicated else attributes_before(masked, block.start(), text):
                if attribute != GATE:
                    problems.append(f"{name}:{line}: the block carries {attribute}; use {GATE} or nothing")
            named, wrong = block_references(name, masked, block.end(), end, crate, dedicated)
            references.extend(named)
            problems.extend(wrong)
        for invocation in found:
            if not dedicated and not any(start < invocation.start() < end for start, end in spans):
                line = line_of(masked, invocation.start())
                problems.append(f"{name}:{line}: refused! is used outside a `const _: fn() = || {{ … }};` block; move it into one")
        problems.extend(module_problems(name, names, masks, texts, members))
    for crate in sorted({crate for _, _, crate in references}):
        defined = macros.get(crate, [])
        if not defined:
            place = min(place for _, place, named in references if named == crate)
            problems.append(f"{place}: crate {crate} defines no refused! macro in a {REFERENCES} file; define it there")
        for place, _ in defined[1:]:
            problems.append(f"{place}: crate {crate} defines refused! a second time; remove it")
        if defined and not defined[0][1]:
            problems.append(
                f"{defined[0][0]}: give the refused! macro one arm, `($write:expr)`, that marks "
                '`let _ = $write;` with #[expect(clippy::disallowed_methods, reason = "…")]'
            )
    return references, problems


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


def shadow_configs(root, names):
    found = {name for name in names if PurePosixPath(name).name in CONFIG_NAMES and name != "clippy.toml"}
    folders = {PurePosixPath(".")}
    for name in names:
        folder = PurePosixPath(name).parent
        if PurePosixPath(name).name == "Cargo.toml":
            while folder != PurePosixPath("."):
                folders.add(folder)
                folder = folder.parent
    for folder in folders:
        for config in CONFIG_NAMES:
            candidate = str(folder / config)
            if candidate != "clippy.toml" and os.path.lexists(root / candidate):
                found.add(candidate)
    return sorted(found)


def check(root):
    names = known_files(root)
    if "clippy.toml" not in names:
        raise Unreadable("clippy.toml: missing at the root")
    paths = listed_paths(root)
    rows = read(root, "clippy.toml").split("\n")

    def lines(path):
        quoted = re.compile(f"[\"']{re.escape(path)}[\"']")
        return [number for number, row in enumerate(rows, start=1) if quoted.search(row)] or [1]

    problems = []
    for path in sorted(set(paths)):
        for again in lines(path)[1 : paths.count(path)]:
            problems.append(f"clippy.toml:{again}: {path} is listed again; remove this entry")
    own = Path(__file__).read_text(encoding="utf-8")
    for path in sorted(NOT_DEVICE_WRITES - set(paths)):
        problems.append(f"{TOOL}:{line_of(own, own.index('NOT_DEVICE_WRITES ='))}: {path} is not in clippy.toml; remove it here")

    for name in shadow_configs(root, names):
        problems.append(f"{name}:1: Clippy would read this instead of the root clippy.toml; remove it")
    for name in names:
        settings = name.startswith(SETTING_PLACES) or PurePosixPath(name).name == "Cargo.toml"
        if not settings or name == TOOL or name.endswith(".md") or not os.path.isfile(root / name):
            continue
        try:
            text = (root / name).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        for number, row in enumerate(text.split("\n"), start=1):
            for setting, why in SETTINGS:
                if found := setting.search(row):
                    problems.append(f"{name}:{number}: {why.format(*found.groups())}")

    writes = [path for path in paths if path not in NOT_DEVICE_WRITES]
    if not writes:
        raise Unreadable("clippy.toml: lists no device write")
    references, found = read_references(root, names, workspace_members(root, names))
    if not references:
        raise Unreadable("crates/: no refused!(…) reference names a write")
    problems.extend(found)
    places = {}
    for path, place, _ in references:
        places.setdefault(path, []).append(place)
    for path in sorted(set(writes)):
        if path not in places:
            near = max(references, key=lambda reference: shared(reference[0], path))
            where = near[1] if shared(near[0], path) else f"a {REFERENCES}.rs that reaches it"
            problems.append(f"clippy.toml:{lines(path)[0]}: {path} is named by no reference; add a refused!(…); next to {where}")
        for again in places.get(path, [])[1:]:
            problems.append(f"{again}: {path} is named again, first at {places[path][0]}; remove this reference")
    for path, place, _ in references:
        if path not in writes:
            problems.append(f"{place}: {path} is not a device write listed in clippy.toml; list it there or remove the reference")
    return problems, len(set(writes))


def shared(one, other):
    count = 0
    for left, right in zip(one.split("::"), other.split("::")):
        if left != right:
            break
        count += 1
    return count


ENTRY = '    {{ path = "{}", reason = "a device write: only where marked with #[expect] (docs/06_architecture.md)" }},'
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
    "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n',
    "crates/engine/Cargo.toml": '[package]\nname = "engine"\n',
    "crates/engine/src/lib.rs": "#![deny(clippy::disallowed_methods)]\npub mod session;\n#[cfg(clippy)]\nmod refused_writes;\n",
    "crates/engine/src/session.rs": 'pub trait Port {\n    fn save(&mut self);\n}\nconst BRACE: char = \'{\';\nconst NOTE: &str = "refused!(x) }";\n',
    "crates/engine/src/refused_writes.rs": MACRO + textwrap.dedent("""
        pub(crate) use refused;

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
ENGINE = "crates/engine/src/refused_writes.rs"
CLI = "crates/tool-cli/src/out/refused_writes.rs"
WRITE = "    refused!(<device::Dev>::write);\n"
SPAWN = '    { path = "std::thread::spawn", reason = "a thread that cannot start panics" },\n'
DECLARED = "#[cfg(clippy)]\nmod refused_writes;\n"
NAMED_BY_NO = "clippy.toml:3: device::Dev::write is named by no"


def before_end(row):
    return lambda text: text[: text.rindex("};")] + f"    {row}\n" + text[text.rindex("};") :]


def replace(old, new):
    return lambda text: text.replace(old, new)


def moved(old, new):
    return {old: None, new: lambda _: SAMPLE[old]}


SESSION = "crates/engine/src/session.rs"
HIDDEN_BLOCK = "#[cfg(clippy)]\nconst _: fn() = || {\n    use crate::refused_writes::refused;\n    refused!(<device::Dev>::write);\n};\n"


def hide(before, after=""):
    return {SESSION: lambda text: text + before + HIDDEN_BLOCK + after, ENGINE: replace(WRITE, "")}


CASES = [
    ("a clean tree", {}, 0, ["3 listed write(s), each named once"]),
    ("a clean tree, committed", {"!commit": True}, 0, ["3 listed write(s), each named once"]),
    ("a parent module in a mod.rs", moved("crates/tool-cli/src/out.rs", "crates/tool-cli/src/out/mod.rs"), 0, ["each named once"]),
    ("references in a mod.rs", moved(CLI, "crates/tool-cli/src/out/refused_writes/mod.rs"), 0, ["each named once"]),
    ("a block in another file", hide(""), 0, ["each named once"]),
    ("harmless code and prose", {
        "crates/engine/src/lib.rs": lambda text: "#![cfg_attr(not(test), warn(clippy::unwrap_used))]\n#![deny(unfulfilled_lint_expectations)]\n" + text,
        SESSION: lambda text: text + "pub fn check(refused: u8) -> bool {\n    refused != 0\n}\n#[expect(dead_code, reason = \"allow(warnings)\")]\nfn unused() {}\n",
        ".github/NOTES.md": "Never set CLIPPY_CONF_DIR in CI. Avoid --cap-lints and `-A warnings`.\n",
        "tools/check.sh": lambda text: text + "unset CLIPPY_CONF_DIR\ncargo clippy -- -D warnings -W unfulfilled_lint_expectations\n",
        CLI: replace("fn(&mut u8)", "fn(&mut u8, &'static [u8; 2], *const u8)")}, 0, ["each named once"]),
    ("a doubled entry", {"clippy.toml": replace("]\n", ENTRY.format("device::Dev::write") + "\n]\n")}, 1,
     ["clippy.toml:6: device::Dev::write is listed again; remove this entry"]),
    ("a misspelt entry", {"clippy.toml": replace("Dev::write", "Dev::writ")}, 1,
     [f"clippy.toml:3: device::Dev::writ is named by no reference; add a refused!(…); next to {ENGINE}:14",
      f"{ENGINE}:14: device::Dev::write is not a device write listed in clippy.toml; list it there or remove the reference"]),
    ("a removed entry", {"clippy.toml": replace(ENTRY.format("tool::out::restore") + "\n", "")}, 1,
     [f"{CLI}:12: tool::out::restore is not a device write listed"]),
    ("a removed reference", {ENGINE: replace(WRITE, "")}, 1, [NAMED_BY_NO + " reference; add a refused!(…); next to a refused_writes.rs that reaches it"]),
    ("a doubled reference", {ENGINE: before_end("refused!(<device::Dev>::write);")}, 1,
     [f"{ENGINE}:16: device::Dev::write is named again, first at {ENGINE}:14; remove this reference"]),
    ("a reference to a write not listed", {ENGINE: before_end("refused!(<device::Dev>::read);")}, 1,
     [f"{ENGINE}:16: device::Dev::read is not a device write listed"]),
    ("a clippy.toml in a crate", {"crates/tool-cli/clippy.toml": 'msrv = "1.0"\n'}, 1,
     ["crates/tool-cli/clippy.toml:1: Clippy would read this instead"]),
    ("a .clippy.toml at the root", {".clippy.toml": 'msrv = "1.0"\n'}, 1, [".clippy.toml:1: Clippy would read this instead"]),
    ("a .clippy.toml git ignores", {"crates/tool-cli/.gitignore": ".clippy.toml\n", "crates/tool-cli/.clippy.toml": 'msrv = "1.0"\n'}, 1,
     ["crates/tool-cli/.clippy.toml:1: Clippy would read this instead"]),
    ("an ignored clippy.toml beside a lone manifest", {".gitignore": "crates/x/clippy.toml\n", "crates/x/clippy.toml": 'msrv = "1.0"\n',
                                                       "crates/x/Cargo.toml": '[package]\nname = "x"\n[lib]\npath = "../engine/src/session.rs"\n'}, 1,
     ["crates/x/clippy.toml:1: Clippy would read this instead"]),
    ("CLIPPY_CONF_DIR in a workflow", {".github/workflows/ci.yml": lambda text: text + "        env:\n          CLIPPY_CONF_DIR: crates\n"}, 1,
     [".github/workflows/ci.yml:6: sets CLIPPY_CONF_DIR, so Clippy would read another list; remove it"]),
    ("CLIPPY_CONF_DIR in a tool", {"tools/check.sh": replace("cargo", "CLIPPY_CONF_DIR=x cargo")}, 1,
     ["tools/check.sh:2: sets CLIPPY_CONF_DIR"]),
    ("CLIPPY_CONF_DIR in Cargo's settings", {".cargo/config.toml": '[env]\nCLIPPY_CONF_DIR = "crates"\n'}, 1,
     [".cargo/config.toml:2: sets CLIPPY_CONF_DIR"]),
    ("capped lints in Cargo's settings", {".cargo/config.toml": '[build]\nrustflags = ["--cap-lints", "warn"]\n'}, 1,
     [".cargo/config.toml:2: caps lints, so a write that names nothing would pass Clippy; remove --cap-lints"]),
    ("allowed warnings in Cargo's settings", {".cargo/config.toml": '[build]\nrustflags = ["-A", "unfulfilled-lint-expectations",\n    "-Awarnings"]\n'}, 1,
     [".cargo/config.toml:2: allows unfulfilled-lint-expectations, so", ".cargo/config.toml:3: allows warnings, so"]),
    ("allowed warnings in a workflow", {".github/workflows/ci.yml": replace("cargo clippy", "cargo clippy -- -D warnings --allow=warnings")}, 1,
     [".github/workflows/ci.yml:4: allows warnings, so a write that names nothing would pass Clippy; remove it"]),
    ("an allowed unfulfilled expectation in a manifest",
     {"crates/engine/Cargo.toml": lambda text: text + '[lints.rust]\nunfulfilled-lint-expectations = { level = "allow" }\n'}, 1,
     ["crates/engine/Cargo.toml:4: allows unfulfilled-lint-expectations"]),
    ("allowed warnings in the workspace", {"Cargo.toml": lambda text: text + '[workspace.lints.rust]\nwarnings = "allow"\n'}, 1,
     ["Cargo.toml:4: allows warnings"]),
    ("an allowed unfulfilled expectation in code",
     {"crates/engine/src/lib.rs": lambda text: "#![cfg_attr(clippy, allow(unfulfilled_lint_expectations))]\n" + text}, 1,
     ["crates/engine/src/lib.rs:1: allows unfulfilled_lint_expectations, so a write that names nothing would pass Clippy; remove"]),
    ("expected warnings in code", {"crates/tool-cli/src/out.rs": lambda text: "#![expect(dead_code, warnings)]\n" + text}, 1,
     ["crates/tool-cli/src/out.rs:1: expects warnings"]),
    ("spawn no longer listed", {"clippy.toml": replace(SPAWN, "")}, 1,
     [f"{TOOL}:20: std::thread::spawn is not in clippy.toml; remove it here"]),
    ("spawn named as a device write", {ENGINE: before_end("refused!(std::thread::spawn);")}, 1,
     [f"{ENGINE}:16: std::thread::spawn is not a device write listed"]),
    ("a reference outside the block", {ENGINE: lambda text: text + "fn f() {\n    refused!(<device::Dev>::write);\n}\n"}, 1,
     [f"{ENGINE}:17: a refused_writes file holds only"]),
    ("a reference outside a block in another file", {SESSION: lambda text: text + "fn f() {\n    refused!(<device::Dev>::write);\n}\n"}, 1,
     [f"{SESSION}:7: refused! is used outside a `const _: fn() = || {{ … }};` block; move it into one"]),
    ("a reference under its own cfg", {ENGINE: replace(WRITE, "    #[cfg(any())]\n" + WRITE)}, 1,
     [f"{ENGINE}:14: the block holds more than refused!(…); and `use crate::refused_writes::refused;`; move this out"]),
    ("a reference in a string", {ENGINE: replace(WRITE, '    let _ = "refused!(<device::Dev>::write);";\n')}, 1,
     [f"{ENGINE}:14: the block holds more than", NAMED_BY_NO]),
    ("a reference in a comment", {ENGINE: replace(WRITE, "    // refused!(<device::Dev>::write);\n")}, 1, [NAMED_BY_NO]),
    ("a reference not followed by ;", {ENGINE: replace("write);", "write)")}, 1,
     [f"{ENGINE}:14: the reference has no ; after it; add one"]),
    ("a block under another cfg", {ENGINE: replace("const _", "#[cfg(test)]\nconst _")}, 1,
     [f"{ENGINE}:13: a refused_writes file holds only"]),
    ("a block under a spaced cfg", hide("# [cfg(any())]\n"), 1, [f"{SESSION}:8: the block carries #[cfg(any())]"]),
    ("a block inside a module", {SESSION: lambda text: text + "mod inner {\n    const _: fn() = || {\n"
                                 "        use crate::refused_writes::refused;\n        refused!(<device::Dev>::write);\n    };\n}\n",
                                 ENGINE: replace(WRITE, "")}, 1,
     [f"{SESSION}:7: the block sits inside another item"]),
    ("a block without the import", {SESSION: lambda text: text + HIDDEN_BLOCK.replace("    use crate::refused_writes::refused;\n", ""),
                                    ENGINE: replace(WRITE, "")}, 1,
     [f"{SESSION}:8: the block does not begin with `use crate::refused_writes::refused;`; add it first"]),
    ("a block in a comment", hide("/* ", "*/\n"), 1, [NAMED_BY_NO]),
    ("a block in a nested comment", hide("/* outer /* inner */\n", "*/\n"), 1, [NAMED_BY_NO]),
    ("a block after an escaped quote", hide('const S: &str = "\\";\n', '";\n'), 1, [NAMED_BY_NO]),
    ("a block in a raw string", hide('const S: &str = r#"x"y\n', '"#;\n'), 1, [NAMED_BY_NO]),
    ("an inner cfg in the reference file", {CLI: lambda text: "#![cfg(not(clippy))]\n" + text}, 1,
     [f"{CLI}:1: the file is compiled only under #![cfg(not(clippy))]"]),
    ("an inner cfg in a parent", {"crates/tool-cli/src/out.rs": lambda text: "#![cfg(any())]\n" + text}, 1,
     ["crates/tool-cli/src/out.rs:1: the file is compiled only under #![cfg(any())]"]),
    ("an inner cfg above two references", {**hide(""), "crates/engine/src/lib.rs": lambda text: "#![cfg(any())]\n" + text}, 1,
     ["crates/engine/src/lib.rs:1: the file is compiled only under #![cfg(any())]"]),
    ("a module under another cfg", {"crates/tool-cli/src/main.rs": "#[cfg(test)]\nmod out;\n"}, 1,
     ["crates/tool-cli/src/main.rs:2: crates/tool-cli/src/out.rs is declared under #[cfg(test)]"]),
    ("a module under a long cfg", {"crates/tool-cli/src/out.rs": replace(DECLARED, "#[cfg(all(\n    not(clippy),\n    unix\n))]\nmod refused_writes;\n")}, 1,
     [f"crates/tool-cli/src/out.rs:6: {CLI} is declared under #[cfg(all(not(clippy),unix))]"]),
    ("a module under a cfg_attr", {"crates/tool-cli/src/out.rs": replace(DECLARED, "#[cfg_attr(all(), cfg(any()))]\nmod refused_writes;\n")}, 1,
     [f"crates/tool-cli/src/out.rs:3: {CLI} is declared under #[cfg_attr(all(),cfg(any()))]"]),
    ("a module under a cfg after comments", {"crates/tool-cli/src/out.rs": replace(
        DECLARED, '/* a\n   note */\nconst R: &str = r#"x"y"#;\n// SAFETY: a note\n#[cfg(any())]\nmod refused_writes;\n')}, 1,
     [f"crates/tool-cli/src/out.rs:7: {CLI} is declared under #[cfg(any())]"]),
    ("a module with a path", {"crates/tool-cli/src/out.rs": replace(DECLARED, DECLARED.replace("mod", '#[path = "none.rs"]\nmod'))}, 1,
     [f'crates/tool-cli/src/out.rs:4: {CLI} is declared under #[path="none.rs"]']),
    ("a module under a cfg and a bracketed attribute",
     {"crates/tool-cli/src/out.rs": replace(DECLARED, '#[cfg(any())]\n#[doc = concat!["x"]]\nmod refused_writes;\n')}, 1,
     [f"crates/tool-cli/src/out.rs:4: {CLI} is declared under #[cfg(any())]"]),
    ("a module inside a hidden module", {"crates/tool-cli/src/out.rs": replace(DECLARED, "#[cfg(any())]\nmod hidden {\n    mod refused_writes;\n}\n")}, 1,
     [f"crates/tool-cli/src/out.rs:4: {CLI} is declared inside another item"]),
    ("a module nobody declares", {"crates/engine/src/lib.rs": "pub mod session;\n"}, 1,
     [f"{ENGINE}:1: no module declares this file, so Clippy never reads it; declare it with `mod`, or move the references"]),
    ("a block in a nested src/lib.rs", {"crates/engine/tests/src/lib.rs": HIDDEN_BLOCK, ENGINE: replace(WRITE, "")}, 1,
     ["crates/engine/tests/src/lib.rs:1: no module declares this file"]),
    ("a block in a file that is not Rust", {"crates/engine/src/session.txt": HIDDEN_BLOCK, ENGINE: replace(WRITE, "")}, 1, [NAMED_BY_NO]),
    ("a block in a main.rs below src", {"crates/engine/src/lib.rs": lambda text: text + "#[cfg(any())]\nmod hide;\n",
                                        "crates/engine/src/hide/main.rs": HIDDEN_BLOCK, ENGINE: replace(WRITE, "")}, 1,
     ["crates/engine/src/hide/main.rs:1: no module declares this file"]),
    ("a crate the members leave out", {"Cargo.toml": '[workspace]\nmembers = ["crates/engine"]\n'}, 1,
     ["crates/tool-cli/src/main.rs:1: Cargo.toml's [workspace] does not build crates/tool-cli"]),
    ("a crate the workspace excludes", {"Cargo.toml": lambda text: text + 'exclude = ["crates/tool-cli"]\n'}, 1,
     ["crates/tool-cli/src/main.rs:1: Cargo.toml's [workspace] does not build crates/tool-cli; add it to members or move the references"]),
    ("a macro without the expectation", {ENGINE: replace("expect(", "allow(")}, 1,
     [f"{ENGINE}:1: give the refused! macro one arm"]),
    ("a macro that expects another lint", {ENGINE: replace("clippy::disallowed_methods", "clippy::print_stdout")}, 1,
     [f"{ENGINE}:1: give the refused! macro one arm"]),
    ("a macro with a second arm", {CLI: replace("    ($write:expr)", "    (crate::out::restore as $shape:ty) => {};\n    ($write:expr)")}, 1,
     [f"{CLI}:1: give the refused! macro one arm"]),
    ("a crate without the macro", {ENGINE: replace("macro_rules! refused", "macro_rules! named")}, 1,
     [f"{ENGINE}:14: crate engine defines no refused! macro in a refused_writes file; define it there", f"{ENGINE}:1: a refused_writes file holds only"]),
    ("a second macro", {"crates/tool-cli/src/main.rs": lambda text: MACRO + text}, 1,
     ["crates/tool-cli/src/main.rs:1: the refused! macro is defined outside a refused_writes file; remove it"]),
    ("a second macro in the file", {CLI: lambda text: text + MACRO}, 1, [f"{CLI}:17: crate tool defines refused! a second time; remove it"]),
    ("another item called refused", {"crates/tool-cli/src/out.rs": lambda text: text + "use crate::noop as refused;\n"}, 1,
     ["crates/tool-cli/src/out.rs:4: names something else refused; rename it"]),
    ("an entry without a path", {"clippy.toml": replace(SPAWN, SPAWN + '    { reason = "no path" },\n')}, 2,
     ["clippy.toml: disallowed-methods entry 2 has no path"]),
    ("an unparsable clippy.toml", {"clippy.toml": "disallowed-methods = [\n"}, 2, ["clippy.toml: cannot be parsed"]),
    ("a clippy.toml without entries", {"clippy.toml": "disallowed-methods = []\n"}, 2, ["clippy.toml: lists no disallowed-methods"]),
    ("only spawn listed", {"clippy.toml": "disallowed-methods = [\n" + SPAWN + "]\n"}, 2, ["clippy.toml: lists no device write"]),
    ("no clippy.toml", {"clippy.toml": None}, 2, ["clippy.toml: missing at the root"]),
    ("no references", {ENGINE: None, CLI: None}, 2, ["crates/: no refused!(…) reference"]),
    ("an unclosed reference", {ENGINE: replace("write);", "write;")}, 2, [f"{ENGINE}:14: cannot read the reference"]),
    ("an unclosed block", {CLI: lambda text: text[: text.rindex("};")] + "}\n"}, 2, [f"{CLI}:11: the const _ block does not close"]),
    ("a reference by a short name", {ENGINE: replace("dyn crate::session::Port", "dyn Port")}, 2,
     [f"{ENGINE}:15: cannot read the reference '<dyn Port>::save'; start it with"]),
    ("a reference from super", {ENGINE: replace("<dyn crate::session::Port>::save", "super::session::save")}, 2,
     [f"{ENGINE}:15: cannot read the reference 'super::session::save'; start it with"]),
    ("a reference to a generic type", {ENGINE: replace("<device::Dev>", "<device::Dev<u8>>")}, 2,
     [f"{ENGINE}:14: cannot read the reference '<device::Dev<u8>>::write'; write"]),
]


def run(root):
    try:
        problems, count = check(root)
    except Unreadable as error:
        return 2, [f"lint-writes: {error}"]
    if problems:
        return 1, list(dict.fromkeys(problems))
    return 0, [f"{count} listed write(s), each named once: fine"]


def make_tree(root, changes):
    subprocess.run(["git", "init", "-q", str(root)], check=True, capture_output=True)
    files = dict(SAMPLE)
    for name, change in changes.items():
        if not name.startswith("!"):
            files[name] = change(files.get(name)) if callable(change) else change
    for name, text in files.items():
        if text is not None:
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text, encoding="utf-8")
    if changes.get("!commit"):
        git = ["git", "-C", str(root), "-c", "user.name=lint", "-c", "user.email=lint@example.invalid", "-c", "commit.gpgsign=false"]
        subprocess.run([*git, "add", "-A"], check=True, capture_output=True)
        subprocess.run([*git, "commit", "-q", "--no-verify", "-m", "sample"], check=True, capture_output=True)


def self_test():
    failed = []
    for title, changes, wanted_status, wanted in CASES:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            make_tree(root, changes)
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
            "write. References sit in `const _: fn() = || { … };` blocks that hold nothing else, in modules "
            "that a workspace crate's src/lib.rs or src/main.rs declares for Clippy; the one-arm refused! macro marks each with "
            "#[expect(clippy::disallowed_methods)], so Clippy fails on an entry that names no function. "
            "std::thread::spawn is listed for another reason and needs no reference. It also refuses a "
            "doubled entry, any other clippy.toml or .clippy.toml where Clippy would look, and "
            "CLIPPY_CONF_DIR, --cap-lints, or an allowed unfulfilled_lint_expectations or warnings, since Clippy would then read "
            "another list or let the expectation pass. Prints each problem and exits with 1; exits with 2 if "
            "it cannot read the list or the references, or finds none. Needs Python 3.11 and git."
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
