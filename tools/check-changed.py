#!/usr/bin/env python3
"""Runs the checks for what changed, and only those.

    tools/check-changed.py           against the merge base with origin/main
    tools/check-changed.py REF       against the merge base with REF
    tools/check-changed.py --list    print the commands and run nothing

Uncommitted and untracked files count. A changed crate brings the lints and
tests of every crate that uses it; lang/ counts as coldplate-i18n, and
Cargo.toml or Cargo.lock bring every crate. Cargo runs in the coldplate-dev
container (tools/dev). Before a push or a package build, run the full suite
(CONTRIBUTING.md).

Needs Python 3.11 and git.
"""

import argparse
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EVERY_CRATE = {"Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "rust-toolchain"}


def git(*arguments):
    return subprocess.run(
        ["git", *arguments], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout


def changed_files(ref):
    if ref is None:
        known = git("branch", "--remotes", "--list", "origin/main").strip()
        ref = "origin/main" if known else "main"
    base = git("merge-base", "HEAD", ref).strip()
    names = git("diff", "--name-only", base).splitlines()
    names += git("ls-files", "--others", "--exclude-standard").splitlines()
    return sorted(set(names))


def crates():
    """Each crate's folder, by package name, and the crates each one uses."""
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


def plan(files):
    folders, uses = crates()
    touched = set()
    for file in files:
        if file in EVERY_CRATE:
            touched |= set(folders)
        elif file.startswith("lang/"):
            touched.add("coldplate-i18n")
        for name, folder in folders.items():
            if file.startswith(folder + "/"):
                touched.add(name)
    affected = sorted(with_users(touched, uses))

    commands = []
    if touched:
        packages = [part for name in sorted(touched) for part in ("-p", name)]
        commands.append(["tools/dev", "cargo", "fmt", "--check", *packages])
    if affected:
        packages = [part for name in affected for part in ("-p", name)]
        commands.append(
            ["tools/dev", "cargo", "clippy", "--locked", "--all-targets", *packages,
             "--", "-D", "warnings"]
        )
        commands.append(["tools/dev", "cargo", "test", "--locked", *packages])

    if "tools/extract-texts.py" in files:
        commands.append(["python3", "tools/extract-texts.py", "--self-test"])
    if any(
        file.startswith(("crates/", "lang/")) and file.endswith((".rs", ".slint", ".po", ".pot"))
        for file in files
    ) or "tools/extract-texts.py" in files:
        commands.append(["python3", "tools/extract-texts.py", "--check", "--complete", "de"])

    if "tools/lint-docs.py" in files:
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
    if "CHANGELOG.md" in files or "tools/lint-changelog.py" in files:
        commands.append(["python3", "tools/lint-changelog.py"])
    return touched, affected, commands


def main():
    parser = argparse.ArgumentParser(description="Runs the checks for what changed, and only those.")
    parser.add_argument("ref", nargs="?", help="compare with the merge base with this; origin/main if left out")
    parser.add_argument("--list", action="store_true", help="print the commands and run nothing")
    arguments = parser.parse_args()

    try:
        files = changed_files(arguments.ref)
    except subprocess.CalledProcessError as error:
        print(f"check-changed: git failed: {error.stderr.strip()}", file=sys.stderr)
        return 2
    touched, affected, commands = plan(files)
    print(f"{len(files)} files changed")
    if affected:
        print(f"crates changed: {', '.join(sorted(touched)) or 'none'}")
        print(f"crates checked: {', '.join(affected)}")
    if not commands:
        print("nothing to check")
        return 0

    failed = []
    for command in commands:
        line = " ".join(command)
        print(f"\n$ {line}", flush=True)
        if not arguments.list and subprocess.run(command, cwd=ROOT).returncode != 0:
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
