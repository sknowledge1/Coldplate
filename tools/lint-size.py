#!/usr/bin/env python3
import argparse
import ast
import json
import os
import re
import resource
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
SELF = "tools/lint-size.py"
DEFAULT_BUDGET = 1000
ROOM = 500
SLACK = 1000
FOLDERS = ("crates/", "fuzz/", "tools/", "collect_devices/", "packaging/")
SUFFIXES = {".rs", ".slint", ".py", ".sh", ".bash"}
SCRIPT = re.compile(r"#!.*\b(?:python3?|(?:ba)?sh)\b")
BUDGETS = {
    "crates/coldplate-engine/src/aquaero/edits.rs": 1500,
    "crates/coldplate-engine/src/host.rs": 2500,
    "crates/coldplate-engine/src/server.rs": 3000,
    "crates/coldplate-engine/src/session.rs": 2000,
    "crates/coldplate-engine/src/session/assistant.rs": 1500,
    "crates/coldplate-engine/src/session/requests.rs": 1500,
    "crates/coldplate-engine/src/web.rs": 1500,
    "crates/coldplate-engine/src/web/api.rs": 2000,
    "crates/coldplate-ipc/src/aquaero.rs": 2500,
    "crates/coldplate-ipc/src/farbwerk.rs": 1500,
    "crates/coldplate-ipc/src/highflow.rs": 1500,
    "crates/coldplate-ipc/src/lib.rs": 2000,
    "crates/coldplate-ipc/src/play.rs": 1500,
    "crates/coldplate-ipc/src/quadro.rs": 1500,
    "crates/coldplate-proto/src/aquaero.rs": 3500,
    "crates/coldplate-proto/src/farbwerk360/settings.rs": 1500,
    "crates/coldplate-proto/src/octo/rgbpx.rs": 1500,
    "crates/coldplate-ui/src/controller.rs": 3500,
    "crates/coldplate-ui/src/controller/aquaero.rs": 2500,
    "crates/coldplate-ui/src/controller/data.rs": 3000,
    "crates/coldplate-ui/src/controller/pages.rs": 4000,
    "crates/coldplate-ui/src/controller/play.rs": 3000,
    "crates/coldplate-ui/src/controller/quadro.rs": 1500,
    "crates/coldplate-ui/src/controller/rgbpx.rs": 1500,
    "crates/coldplate-ui/src/demo.rs": 3000,
    "crates/coldplate-ui/src/logchart.rs": 1500,
    "crates/coldplate-ui/src/main.rs": 1500,
    "crates/coldplate-ui/src/pages/model.rs": 1500,
    "crates/coldplate-ui/src/pages/sensor_import.rs": 1500,
    "crates/coldplate-ui/ui/app-pages.slint": 2000,
    "crates/coldplate-ui/ui/app.slint": 2000,
    "crates/coldplate-ui/ui/fans-page.slint": 2000,
    "crates/coldplate-ui/ui/log-pages.slint": 1500,
    "crates/coldplate-ui/ui/overview-page.slint": 1500,
    "crates/coldplate-ui/ui/play-pages.slint": 1500,
    "crates/coldplate-ui/ui/widgets.slint": 2000,
    "crates/coldplatectl/src/farbwerk360.rs": 1500,
    "crates/coldplatectl/src/octo.rs": 1500,
    "tools/extract-texts.py": 1500,
    "tools/lint-comments.py": 1500,
}
TABLE = re.compile(r"^BUDGETS = \{\n(?:[ \t]+\S.*\n)*\}\n", re.M)
SPLIT = (
    f"split it; if it should stay one file, raise its budget with {SELF} --write and say why in the pull "
    "request"
)
DROP = f"drop its entry with {SELF} --write"
LOWER = f"lower its budget with {SELF} --write"


def counted(root, name):
    if name.startswith("crates/coldplate-proto/src/generated/") or name in {
        "crates/coldplate-ui/src/controller/fan_controls.rs", "crates/coldplate-ui/ui/controller-editors.slint"
    }:
        return False
    path = root / name
    if not name.startswith(FOLDERS) or not path.is_file() or path.is_symlink():
        return False
    if suffix := PurePosixPath(name).suffix:
        return suffix in SUFFIXES
    with path.open("rb") as file:
        return bool(SCRIPT.match(file.readline(200).decode("utf-8", "replace")))


def lines(path):
    data = path.read_bytes()
    return data.count(b"\n") + (1 if data and not data.endswith(b"\n") else 0)


def known(root):
    command = ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"]
    listed = subprocess.run(command, cwd=root, capture_output=True, text=True, check=True)
    return {name for name in listed.stdout.split("\0") if name}


def measure(root, names):
    return {name: lines(root / name) for name in names if counted(root, name)}


def judge(names, counts, budgets):
    problems = []
    for name in sorted(names):
        count, budget = counts.get(name), budgets.get(name)
        if count is None:
            if budget is not None:
                problems.append(f"{name}: listed with a budget of {budget}, but no such source file; {DROP}")
        elif budget is None:
            if count > DEFAULT_BUDGET:
                problems.append(f"{name}: {count} lines, over the default budget of {DEFAULT_BUDGET}; {SPLIT}")
        elif count <= DEFAULT_BUDGET:
            problems.append(
                f"{name}: {count} lines, within the default budget of {DEFAULT_BUDGET}, "
                f"but listed with {budget}; {DROP}"
            )
        elif count > budget:
            problems.append(f"{name}: {count} lines, over its budget of {budget}; {SPLIT}")
        elif budget - count >= SLACK:
            problems.append(f"{name}: {count} lines, {budget - count} under its budget of {budget}; {LOWER}")
    return problems


def table(counts, budgets):
    return {
        name: budgets[name] if count <= budgets.get(name, 0) < count + SLACK else count + ROOM
        for name, count in sorted(counts.items())
        if count > DEFAULT_BUDGET
    }


def rendered(budgets):
    rows = "".join(f"    {json.dumps(name, ensure_ascii=False)}: {budget},\n" for name, budget in budgets.items())
    return f"BUDGETS = {{\n{rows}}}\n"


def loaded(source):
    found = TABLE.search(source)
    return found and ast.literal_eval(found.group(0).partition("=")[2].strip())


def rewrite(path, budgets):
    source = path.read_text(encoding="utf-8")
    if loaded(source) != BUDGETS:
        raise ValueError(
            "no BUDGETS table that --write can read: one entry a line, the closing brace alone on its line, "
            "and no second table"
        )
    written = TABLE.sub(lambda _: rendered(budgets), source, count=1)
    compile(written, str(path), "exec")
    if loaded(written) != budgets:
        raise ValueError("the new BUDGETS table would not load back")
    if written == source:
        return False
    file = tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=path.parent, prefix=f".{path.name}.", delete=False)
    temporary = Path(file.name)
    try:
        with file:
            file.write(written)
        shutil.copymode(path, temporary)
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)
    return True


def made_up():
    return {
        ".gitignore": "ignored/\n",
        "collect_devices/source/build.sh": "true\n" * 10,
        "collect_devices/source/gui.slint": "x\n" * 1200,
        "crates/a/ignored/big.rs": "x\n" * 5000,
        "crates/a/notes.md": "x\n" * 5000,
        "crates/a/src/exact.rs": "x\n" * 1000,
        "crates/a/src/grown.rs": "x\n" * 1249 + "x",
        "crates/a/src/listed.rs": "x\n" * 1500,
        "crates/a/src/loose.rs": "x\n" * 1500,
        "crates/a/src/over.slint": "x\n" * 1501,
        "crates/a/src/split.rs": "x\n" * 1000,
        "crates/a/src/tight.rs": "x\n" * 1501,
        "docs/far.rs": "x\n" * 5000,
        "fuzz/fuzz_targets/edge.rs": "x\n" * 1001,
        "packaging/appimage/AppRun": "#!/bin/sh\n" + "true\n" * 1000,
        "tools/data.json": "x\n" * 5000,
        "tools/run": "#!/usr/bin/env python3\n" + "pass\n" * 1000,
        "tools/text": "x\n" * 5000,
    }


LINK = ("crates/a/src/link.rs", "../../../docs/far.rs")
TRACKED = [".gitignore", "collect_devices", "crates/a/src"]
TRIED = {
    "collect_devices/source/gui.slint": 1234,
    "crates/a/src/gone.rs": 2000,
    "crates/a/src/listed.rs": 1500,
    "crates/a/src/loose.rs": 2500,
    "crates/a/src/over.slint": 1500,
    "crates/a/src/split.rs": 1500,
    "crates/a/src/tight.rs": 2500,
    "fuzz/fuzz_targets/edge.rs": 1500,
}
FOUND = [
    "crates/a/src/gone.rs: listed with a budget of 2000, but no such source file; drop",
    "crates/a/src/grown.rs: 1250 lines, over the default budget of 1000; split",
    "crates/a/src/loose.rs: 1500 lines, 1000 under its budget of 2500; lower",
    "crates/a/src/over.slint: 1501 lines, over its budget of 1500; split",
    "crates/a/src/split.rs: 1000 lines, within the default budget of 1000, but listed with 1500; drop",
    "packaging/appimage/AppRun: 1001 lines, over the default budget of 1000; split",
    "tools/run: 1001 lines, over the default budget of 1000; split",
]
WRITTEN = {
    "collect_devices/source/gui.slint": 1234,
    "crates/a/src/grown.rs": 1750,
    "crates/a/src/listed.rs": 1500,
    "crates/a/src/loose.rs": 2000,
    "crates/a/src/over.slint": 2001,
    "crates/a/src/tight.rs": 2500,
    "fuzz/fuzz_targets/edge.rs": 1500,
    "packaging/appimage/AppRun": 1501,
    "tools/run": 1501,
}


def self_test():
    failed = []
    environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    target = ROOT / "target"
    target.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="lint-size-", dir=target) as folder:
        root = Path(folder)
        subprocess.run(["git", "init", "-q", folder], check=True, env=environment)
        for name, text in made_up().items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text, encoding="utf-8")
        (root / LINK[0]).symlink_to(LINK[1])
        subprocess.run(["git", "add", *TRACKED], cwd=root, check=True, env=environment)
        copy = root / SELF
        source = TABLE.sub(lambda _: rendered(TRIED), Path(__file__).read_text(encoding="utf-8"), count=1)
        copy.write_text(source, encoding="utf-8")
        copy.chmod(0o755)
        around = sorted(path.name for path in copy.parent.iterdir())

        def capped():
            resource.setrlimit(resource.RLIMIT_FSIZE, (4096, 4096))

        def expect(arguments, code, wanted, limit=None):
            done = subprocess.run(
                [sys.executable, copy, *arguments],
                cwd=root,
                capture_output=True,
                text=True,
                env=environment,
                preexec_fn=limit,
            )
            got = done.stdout.splitlines()
            if done.returncode != code or len(got) != len(wanted) or not all(
                line.startswith(start) for line, start in zip(got, wanted)
            ):
                failed.append(
                    f"{' '.join(arguments) or 'the whole tree'}: wanted exit {code} and {wanted}, "
                    f"got exit {done.returncode} and {got} {done.stderr.strip()}"
                )

        def kept(what, before):
            beside = sorted(path.name for path in copy.parent.iterdir())
            if copy.read_text(encoding="utf-8") != before or beside != around:
                failed.append(f"{what}: changed {SELF} or left a file beside it: {beside}")

        expect([], 1, FOUND)
        partial = [
            str(root / "crates/a/src/over.slint"),
            "crates/a/src/gone.rs",
            "./crates/a/src/gone.rs",
            "crates/a/src/listed.rs",
            "crates/a/ignored/big.rs",
            "docs/far.rs",
        ]
        expect(partial, 1, [FOUND[0], FOUND[3]])
        expect(["crates/a/src/nothing.rs"], 2, [])
        expect(["--write", "crates/a/src/over.slint"], 2, [])
        expect(["--write"], 2, [], limit=capped)
        kept("--write past a file size limit", source)
        expect(["--write"], 0, [f"{SELF}: wrote {len(WRITTEN)} budget(s)"])
        written = copy.read_text(encoding="utf-8")
        if TABLE.search(written).group(0) != rendered(WRITTEN):
            failed.append(f"--write: wanted {rendered(WRITTEN)}, got {TABLE.search(written).group(0)}")
        if TABLE.sub("", written) != TABLE.sub("", source):
            failed.append("--write: changed more than the table")
        if copy.stat().st_mode & 0o7777 != 0o755:
            failed.append(f"--write: changed the mode to {copy.stat().st_mode & 0o7777:o}")
        expect([], 0, ["13 file(s): fine"])
        expect(["--write"], 0, [f"{SELF}: {len(WRITTEN)} budget(s), unchanged"])
        if copy.read_text(encoding="utf-8") != written:
            failed.append("--write: a second run changed the file")
        tried = rendered(TRIED)
        for what, broken in (
            ("a space after the closing brace", source.replace(tried, tried[:-2] + "} \n")),
            ("the closing brace on the last entry", source.replace(tried, tried[:-3] + "}\n")),
            ("a second table", source.replace(tried, tried + rendered(WRITTEN))),
        ):
            copy.write_text(broken, encoding="utf-8")
            expect(["--write"], 2, [])
            kept(f"--write on {what}", broken)
    for line in failed:
        print(line, file=sys.stderr)
    if failed:
        return 1
    print("the self-test passed: four failures, a partial run, --write, a failed write and three broken tables")
    return 0


def main():
    parser = argparse.ArgumentParser(
        description=(
            "Gives each source file a budget of lines, so that growth is a decision: Rust, Slint, Python and "
            f"shell under {', '.join(FOLDERS)}. A file has {DEFAULT_BUDGET} lines unless BUDGETS in {SELF} "
            f"lists it. --write keeps every entry that holds and gives any other file over {DEFAULT_BUDGET} its "
            f"count plus {ROOM}. Fails when a file is over its budget, and when an entry is out of date: its "
            f"file is gone, within the default, or {SLACK} or more lines under its budget. Prints each problem "
            "and exits with 1."
        )
    )
    parser.add_argument("files", nargs="*", type=Path, help="check only these; left out, every file git knows or would add")
    parser.add_argument(
        "--write",
        action="store_true",
        help=f"rewrite BUDGETS in {SELF} from every file git knows or would add, keep each entry that holds, and exit",
    )
    parser.add_argument("--self-test", action="store_true", help="try the lint on a made-up tree and exit")
    arguments = parser.parse_args()
    if arguments.self_test:
        return self_test()
    if arguments.write and arguments.files:
        parser.error("--write reads the whole tree; give no files")

    try:
        everything = known(ROOT)
    except subprocess.CalledProcessError as error:
        print(f"lint-size: git failed: {error.stderr.strip()}", file=sys.stderr)
        return 2
    if arguments.write:
        budgets = table(measure(ROOT, everything), BUDGETS)
        try:
            changed = rewrite(Path(__file__).resolve(), budgets)
        except (ValueError, SyntaxError, OSError) as error:
            print(f"lint-size: {error}; {SELF} is unchanged", file=sys.stderr)
            return 2
        print(f"{SELF}: wrote {len(budgets)} budget(s)" if changed else f"{SELF}: {len(budgets)} budget(s), unchanged")
        return 0

    if arguments.files:
        names = set()
        for path in arguments.files:
            try:
                name = path.resolve().relative_to(ROOT).as_posix()
            except ValueError:
                name = None
            if name is None or not (path.is_file() or name in BUDGETS):
                print(f"lint-size: not a file in the repository: {path}", file=sys.stderr)
                return 2
            names.add(name)
        counts = measure(ROOT, names & everything)
    else:
        counts = measure(ROOT, everything)
        names = set(counts) | set(BUDGETS)
    problems = judge(names, counts, BUDGETS)
    for line in problems:
        print(line)
        path = ROOT / line.split(": ", 1)[0]
        if path.is_file() and path.suffix in {".rs", ".py", ".slint"}:
            declarations = re.findall(r"^(?:pub(?:\(crate\))? |export )?(?:mod|class|impl|component|struct|enum|def) (\w+)",
                                      path.read_text(), re.M)
            if len(declarations) > 1:
                print("Consider separate modules for " + ", ".join(declarations[:5]), file=sys.stderr)
    if problems:
        print(f"{len(problems)} problem(s)", file=sys.stderr)
        return 1
    print(f"{len(counts)} file(s): fine")
    return 0


if __name__ == "__main__":
    sys.exit(main())
