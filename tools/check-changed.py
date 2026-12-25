#!/usr/bin/env python3
import argparse
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parent.parent
TEMPLATE = "lang/coldplate-ui.pot"
EVERY_CRATE = {"Cargo.toml", "Cargo.lock", "clippy.toml", "rust-toolchain.toml"}
FUZZ = ROOT / "fuzz" / "Cargo.toml"
FUZZ_ALSO = ("fuzz/", "crates/coldplate-ui/src/pages/")
SMALL = (
    ["python3", "tools/device-definitions.py", "--check"],
    ["python3", "tools/extract-texts.py", "--check", "--lint"],
    ["python3", "tools/lint-comments.py"],
    ["python3", "tools/lint-writes.py"],
    ["python3", "tools/lint-size.py"],
    ["python3", "tools/lint-docs.py"],
    ["python3", "tools/lint-changelog.py"],
    ["python3", "-B", "tools/test_pr.py"],
)
SELF_TESTED = {
    "tools/check-changed.py": ("tools/check-changed.py", "tools/verify/"),
    "tools/cargo-slots.py": ("tools/dev", "tools/cargo-slots.py", "tools/cargo_cache.py"),
    "tools/extract-texts.py": ("tools/extract-texts.py",),
    "tools/lint-comments.py": ("tools/lint-comments.py",),
    "tools/lint-writes.py": ("tools/lint-writes.py",),
    "tools/lint-size.py": ("tools/lint-size.py",),
}
APP = "packaging/io.github.sknowledge1.Coldplate"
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


def shell_scripts():
    names = git("ls-files", "--cached", "--others", "--exclude-standard").splitlines()
    return [name for name in names if (ROOT / name).is_file() and re.match(rb"#!.*sh\b", (ROOT / name).read_bytes()[:200])]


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

    for name, parts in SELF_TESTED.items():
        if full or any(file.startswith(parts) for file in files):
            commands.append(["python3", name, "--self-test"])
    if full or files:
        commands.extend(SMALL)
    if full or {"Cargo.toml", "Cargo.lock", "deny.toml"} & set(files):
        commands.append(["tools/dev", "cargo", "deny", "check", "advisories", "bans", "licenses", "sources"])
    if full or any(file.startswith(APP) for file in files):
        commands.append(["tools/dev", "appstreamcli", "validate", "--no-net", f"{APP}.metainfo.xml"])
        commands.append(["tools/dev", "desktop-file-validate", f"{APP}.desktop"])
    if scripts := [name for name in shell_scripts() if full or name in files]:
        commands.append(["tools/dev", "shellcheck", "--", *scripts])
    if full or any(file.startswith(".github/") for file in files) or "tools/zizmor.sh" in files:
        commands.append(["tools/dev", "tools/zizmor.sh"])
    if full:
        oldest = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]["rust-version"]
        commands.append(["tools/dev", "cargo", f"+{oldest}", "check", "--workspace", "--all-targets", "--locked"])
    return touched, affected, commands


def self_test():
    subprocess.run([sys.executable, "-B", "tools/verify/test_verify.py"], cwd=ROOT, check=True)
    if plan([])[2] or any(plan([path]) != (set(), [], list(SMALL)) for path in ("README.md", TEMPLATE)):
        raise SystemExit("the small checks should run for every change")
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
    ] or any(commands.count(small) != 1 for small in SMALL):
        raise SystemExit("full checks should run workspace, bench and small checks once each")
    for path, expected in [
        ("crates/coldplate-ui/ui/app.slint", []),
        ("crates/coldplate-engine/src/lib.rs", [["-p", "coldplate-engine"]]),
    ]:
        tests = [cmd[5:] for cmd in plan([path])[2] if cmd[:3] == ["tools/dev", "cargo", "test"]]
        if tests != expected:
            raise SystemExit(f"unexpected test targets for {path}: {tests}")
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
            "targets. The small checks read the whole tree every time. A tool's own test runs when the tool "
            "changes. The full suite also builds with the oldest supported Rust version. Cargo runs in the "
            "coldplate-dev container (tools/dev). Needs Python 3.11 and git."
        ),
    )
    parser.add_argument("ref", nargs="?", help="compare with the merge base with this; origin/main if left out")
    parser.add_argument("--list", action="store_true", help="print the commands and run nothing")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--full", action="store_true", help="run the full suite instead of the affected subset")
    mode.add_argument("--self-test", action="store_true", help="check the selection rules and exit")
    parser.add_argument("--fresh", action="store_true", help="repeat checks even with matching local evidence")
    arguments = parser.parse_args()
    if arguments.full and arguments.ref is not None:
        parser.error("--full does not take a comparison ref")
    if arguments.self_test:
        return self_test()
    os.environ["COLDPLATE_CARGO_LIVE"] = "0"

    try:
        files = [] if arguments.full else changed_files(arguments.ref)
    except subprocess.CalledProcessError as error:
        print(f"check-changed: git failed: {error.stderr.strip()}", file=sys.stderr)
        return 2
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
