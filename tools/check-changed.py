#!/usr/bin/env python3
import argparse
import importlib.util
import os
import subprocess
import sys
import tomllib
from pathlib import Path

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parent.parent
TEMPLATE = "lang/coldplate-ui.pot"
EVERY_CRATE = {"Cargo.toml", "Cargo.lock", "clippy.toml", "rust-toolchain.toml", "rust-toolchain"}
FUZZ = ROOT / "fuzz" / "Cargo.toml"
FUZZ_ALSO = ("fuzz/", "crates/coldplate-ui/src/pages/")
EVERY_JOB = {".github/workflows/ci.yml", "tools/check-changed.py"}
NO_RUST = ("docs/", ".github/", "packaging/", "tools/")
DEVICE_DEFINITIONS = (
    "crates/coldplate-proto/",
    "docs/devices/support/",
    "TESTED.md",
    "tools/regenerate.py",
    "tools/device-definitions.py",
    "crates/coldplate-ui/src/controller/fan_controls.rs",
    "crates/coldplate-ui/ui/controller-editors.slint",
    "docs/devices/controller-fields.md",
)
BUILT_IN = {
    "crates/coldplate-ui/ui/": ("coldplate-views",),
    "collect_devices/source/": ("coldplate-ui", "coldplatectl"),
    "packaging/udev/": ("coldplate-ipc", "coldplate-ui"),
    "packaging/release-key.pub": ("coldplate-ui",),
    "assets/icons/": ("coldplate-engine", "coldplate-ui"),
}


def git(*arguments):
    return subprocess.run(
        ["git", *arguments], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout


def changed_files(ref):
    if ref is None:
        known = git("branch", "--remotes", "--list", "origin/main").strip()
        ref = "origin/main" if known else "main"
    base = git("merge-base", "HEAD", ref).strip()
    names = git("diff", "--name-only", "--no-renames", base).splitlines()
    names += git("ls-files", "--others", "--exclude-standard").splitlines()
    return sorted(set(names))


def crates():
    folders, uses = {}, {}
    for manifest in sorted(ROOT.glob("crates/*/Cargo.toml")):
        data = tomllib.loads(manifest.read_text("utf-8"))
        name = data["package"]["name"]
        folders[name] = manifest.parent.relative_to(ROOT).as_posix()
        uses[name] = set()
        for table in ("dependencies", "dev-dependencies", "build-dependencies"):
            uses[name] |= set(data.get(table, {}))
    for name in uses:
        uses[name] &= set(folders)
    return folders, uses


def fuzz_reaches(uses):
    if not FUZZ.exists():
        return set()
    reached = set(tomllib.loads(FUZZ.read_text("utf-8")).get("dependencies", {})) & set(uses)
    grew = True
    while grew:
        more = set().union(*(uses[name] for name in reached)) - reached
        reached |= more
        grew = bool(more)
    return reached


def with_users(touched, uses):
    result = set(touched)
    grew = True
    while grew:
        grew = False
        for name, used in uses.items():
            if name not in result and used & result:
                result.add(name)
                grew = True
    return result


def tool(name):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), ROOT / "tools" / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def commented(files):
    lint = tool("lint-comments")
    found = []
    for file in files:
        path = ROOT / file
        if not path.is_file() or path.is_symlink():
            continue
        first = ""
        if Path(file).suffix not in lint.SUFFIXES:
            with path.open("rb") as opened:
                first = opened.readline(200).decode("utf-8", "replace")
        if lint.kind_of(file, first):
            found.append(file)
    return found


def sized(files):
    lint = tool("lint-size")
    return [file for file in files if file in lint.BUDGETS or lint.counted(ROOT, file)]


def plan(files, *, full=False):
    folders, uses = crates()
    touched = set()
    for file in files:
        if file in EVERY_CRATE:
            touched |= set(folders)
        elif file.startswith("lang/") and file != TEMPLATE:
            touched.update(("coldplate-i18n", "coldplate-views"))
        for start, names in BUILT_IN.items():
            if file.startswith(start) and not file.endswith(".md"):
                touched |= set(names) & set(folders)
        for name, folder in folders.items():
            if file.startswith(folder + "/"):
                touched.add(name)
    affected = sorted(folders if full else with_users(touched, uses))

    commands = []
    if full or touched:
        packages = ["--all"] if full else [part for name in sorted(touched) for part in ("-p", name)]
        commands.append(["tools/dev", "cargo", "fmt", "--check", *packages])
    if affected:
        packages = ["--workspace"] if full else [part for name in affected for part in ("-p", name)]
        commands.append(
            ["tools/dev", "cargo", "clippy", "--locked", "--all-targets", *packages,
             "--", "-D", "warnings"]
        )
        tested = [name for name in affected if name not in {"coldplate-ui", "coldplate-views"}]
        if tested:
            targets = (
                ["--workspace", "--exclude", "coldplate-ui"]
                if full else [part for name in tested for part in ("-p", name)]
            )
            commands.append(["tools/dev", "cargo", "test", "--locked", "--no-fail-fast", *targets])
        if "coldplatectl" in affected:
            bench = ["-p", "coldplatectl", "--features", "bench"]
            commands.append(
                ["tools/dev", "cargo", "clippy", "--locked", "--all-targets", *bench,
                 "--", "-D", "warnings"]
            )
            commands.append(["tools/dev", "cargo", "test", "--locked", "--no-fail-fast", *bench])
    if full or any(file.startswith(FUZZ_ALSO) for file in files) or touched & fuzz_reaches(uses):
        fuzz = ["--manifest-path", "fuzz/Cargo.toml"]
        commands.append(["tools/dev", "cargo", "fmt", "--check", *fuzz])
        commands.append(
            ["tools/dev", "cargo", "clippy", "--bins", *fuzz, "--", "-D", "warnings"]
        )

    if not full and "tools/check-changed.py" not in files and any(f.startswith("tools/roadmap/") for f in files):
        commands.append(["python3", "-B", "-m", "unittest", "discover", "-s", "tools/roadmap"])
    if full or any(path.startswith(DEVICE_DEFINITIONS) for path in files):
        commands.append(["python3", "tools/device-definitions.py", "--check"])
    if full or "tools/check-changed.py" in files or any(f.startswith(("tools/streams/", "tools/verify/")) for f in files):
        commands.append(["python3", "tools/check-changed.py", "--self-test"])
    if full or {"tools/dev", "tools/cargo-slots.py", "tools/cargo_cache.py"} & set(files):
        commands.append(["python3", "tools/cargo-slots.py", "--self-test"])
    if full or "tools/extract-texts.py" in files:
        commands.append(["python3", "tools/extract-texts.py", "--self-test"])
    if full or any(
        file.startswith(("crates/", "collect_devices/source/", "lang/")) and file.endswith((".rs", ".slint", ".po", ".pot"))
        for file in files
    ) or "tools/extract-texts.py" in files:
        commands.append(["python3", "tools/extract-texts.py", "--check", "--lint"])

    if full or "tools/lint-comments.py" in files:
        commands.append(["python3", "tools/lint-comments.py", "--self-test"])
        commands.append(["python3", "tools/lint-comments.py"])
    elif checked := commented(files):
        commands.append(["python3", "tools/lint-comments.py", *checked])

    if full or "tools/lint-writes.py" in files:
        commands.append(["python3", "tools/lint-writes.py", "--self-test"])
    if full or any(
        Path(file).name in {"clippy.toml", ".clippy.toml", "Cargo.toml"}
        or file.endswith(".rs")
        or file.startswith((".github/", ".cargo/", "tools/"))
        for file in files
    ):
        commands.append(["python3", "tools/lint-writes.py"])

    if full or "tools/lint-size.py" in files:
        commands.append(["python3", "tools/lint-size.py", "--self-test"])
        commands.append(["python3", "tools/lint-size.py"])
    elif measured := sized(files):
        commands.append(["python3", "tools/lint-size.py", *measured])

    if full or "tools/lint-docs.py" in files:
        commands.append(["python3", "tools/lint-docs.py"])
    else:
        markdown = [
            file for file in files
            if file.endswith(".md")
            and file not in {"CHANGELOG.md", "THIRD-PARTY-NOTICES.md"}
            and (ROOT / file).exists()
        ]
        if markdown:
            commands.append(["python3", "tools/lint-docs.py", *markdown])
    if full or "CHANGELOG.md" in files or "tools/lint-changelog.py" in files:
        commands.append(["python3", "tools/lint-changelog.py"])
    if full or any(file.startswith(".github/") for file in files) or "tools/zizmor.sh" in files:
        commands.append(["tools/dev", "tools/zizmor.sh"])
    return touched, affected, commands


def jobs(files):
    everything = bool(EVERY_JOB & set(files))
    rust = any(
        file != TEMPLATE and not file.endswith(".md")
        and (file.startswith(tuple(BUILT_IN)) or not file.startswith(NO_RUST))
        for file in files
    )
    return {
        "rust": everything or rust,
        "texts": everything or rust or TEMPLATE in files or "tools/extract-texts.py" in files,
        "docs": everything
        or any(file.endswith(".md") for file in files)
        or bool({"tools/lint-docs.py", "tools/lint-changelog.py"} & set(files)),
        "sizes": everything or "tools/lint-size.py" in files or bool(sized(files)),
        "packaging": everything
        or "rust-toolchain.toml" in files
        or any(file.startswith(("packaging/", "tools/")) for file in files),
        "workflows": everything
        or "tools/zizmor.sh" in files
        or any(file.startswith(".github/") for file in files),
    }


def self_test():
    subprocess.run([sys.executable, "-B", "tools/verify/test_verify.py"], cwd=ROOT, check=True)
    subprocess.run([sys.executable, "-B", "tools/streams/test_streams.py"], cwd=ROOT, check=True)
    for path in ("crates/coldplate-proto/definitions/octo.json", *DEVICE_DEFINITIONS[1:]):
        if ["python3", "tools/device-definitions.py", "--check"] not in plan([path])[2]:
            raise SystemExit(f"changes to {path} must check generated files")
    texts = ["python3", "tools/extract-texts.py", "--check", "--lint"]
    if plan([TEMPLATE]) != (set(), [], [texts]):
        raise SystemExit("template changes should select only the text check")
    selected = jobs([TEMPLATE])
    if selected["rust"] or not selected["texts"]:
        raise SystemExit("template changes should select the CI text job without Rust")
    for path in ["crates/coldplate-ui/ui/app.slint", "lang/de/LC_MESSAGES/coldplate-ui.po"]:
        files = [path, TEMPLATE]
        if not jobs(files)["rust"] or not plan(files)[1] or plan(files) != plan([path]):
            raise SystemExit(f"the template must preserve the checks for {path}")
    for path in ("crates/coldplate-views/build.rs", "crates/coldplate-ui/ui/app.slint",
                 "lang/de/LC_MESSAGES/coldplate-ui.po"):
        touched, affected, checks = plan([path])
        if "coldplate-views" not in touched or "coldplate-ui" not in affected:
            raise SystemExit(f"the views and window must be checked for {path}")
        for check in ("fmt", "clippy"):
            if not any(cmd[:3] == ["tools/dev", "cargo", check] and "coldplate-views" in cmd for cmd in checks):
                raise SystemExit(f"the views need {check} for {path}")
    commands = plan([], full=True)[2]
    if plan([TEMPLATE], full=True)[2] != commands:
        raise SystemExit("the full suite must be independent of the diff")
    tests = [cmd for cmd in commands if cmd[:3] == ["tools/dev", "cargo", "test"]]
    if tests != [
        ["tools/dev", "cargo", "test", "--locked", "--no-fail-fast", "--workspace", "--exclude", "coldplate-ui"],
        ["tools/dev", "cargo", "test", "--locked", "--no-fail-fast", "-p", "coldplatectl", "--features", "bench"],
    ] or commands.count(texts) != 1:
        raise SystemExit("full checks should run workspace, bench and text checks once each")
    for path, expected in [
        ("crates/coldplate-ui/ui/app.slint", []),
        ("crates/coldplate-engine/src/lib.rs", [["-p", "coldplate-engine"]]),
    ]:
        tests = [cmd[5:] for cmd in plan([path])[2] if cmd[:3] == ["tools/dev", "cargo", "test"]]
        if tests != expected:
            raise SystemExit(f"unexpected test targets for {path}: {tests}")
    subprocess.run([sys.executable, "-B", "-m", "unittest", "discover", "-s", "tools/roadmap"], cwd=ROOT, check=True)
    print("template, mixed changes and full checks: fine")


def main():
    parser = argparse.ArgumentParser(
        description="Run affected checks or the full local suite.",
        epilog=(
            "Uncommitted and untracked files count, and a renamed file under both its names. A changed "
            "crate brings the lints and tests of every crate that uses it. Changes under lang/ except "
            "the template count as coldplate-i18n and coldplate-views, "
            "a file a crate builds in from packaging/ or assets/ as that crate, and Cargo.toml, Cargo.lock "
            "or clippy.toml bring every crate. fuzz/ and the code it reads bring the lints of the fuzz "
            "targets. A changed file that tools/lint-comments.py or tools/lint-size.py reads brings that "
            "lint. A Rust file, a Cargo.toml, a clippy.toml, or a file in .github/, .cargo/ or tools/ "
            "brings tools/lint-writes.py. Cargo runs in the coldplate-dev container (tools/dev). Needs "
            "Python 3.11 and git."
        ),
    )
    parser.add_argument("ref", nargs="?", help="compare with the merge base with this; origin/main if left out")
    parser.add_argument("--list", action="store_true", help="print the commands and run nothing")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--full", action="store_true", help="run the full suite instead of the affected subset")
    mode.add_argument("--self-test", action="store_true", help="check the selection rules and exit")
    mode.add_argument("--jobs", action="store_true", help="print the CI jobs the change needs and run nothing")
    parser.add_argument("--fresh", action="store_true", help="repeat checks even with matching local evidence")
    arguments = parser.parse_args()
    if arguments.full and arguments.ref is not None:
        parser.error("--full does not take a comparison ref")
    if arguments.self_test:
        return self_test()
    os.environ.pop("COLDPLATE_CARGO_LIVE", None)

    try:
        files = [] if arguments.full else changed_files(arguments.ref)
    except subprocess.CalledProcessError as error:
        print(f"check-changed: git failed: {error.stderr.strip()}", file=sys.stderr)
        return 2
    if arguments.jobs:
        for name, needed in jobs(files).items():
            print(f"{name}={'true' if needed else 'false'}")
        return 0
    touched, affected, commands = plan(files, full=arguments.full)
    if arguments.full:
        print("Full local suite")
    else:
        print(f"{len(files)} files changed")
        if affected:
            print(f"crates changed: {', '.join(sorted(touched)) or 'none'}")
            print(f"crates checked: {', '.join(affected)}")
    if not commands:
        print("nothing to check")
        return 0

    from verify import proof
    folders, uses = crates()
    failed = []
    for command in commands:
        line = " ".join(command)
        print(f"\n$ {line}", flush=True)
        if not arguments.list and proof.run(command, folders, uses, arguments.fresh or arguments.full) != 0:
            failed.append(line)
    if arguments.list:
        return 0
    print()
    for line in failed:
        print(f"failed: {line}", file=sys.stderr)
    print(f"{len(commands) - len(failed)} of {len(commands)} checks passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
