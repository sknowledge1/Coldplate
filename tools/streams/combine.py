import argparse
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from work import HERE, overlap, require, save

sys.path.insert(0, str(HERE.parent))
from regenerate import derived


def git(repo, *args, data=None):
    return subprocess.run(["git", *args], cwd=repo, input=data, check=True, stdout=subprocess.PIPE).stdout


def resolve(repo, ref):
    return git(repo, "rev-parse", "--verify", "--end-of-options", ref + "^{commit}").decode().strip()


def paths(repo, start, end):
    names = git(repo, "diff", "--name-only", "--no-renames", "-z", start, end)
    return {os.fsdecode(path) for path in names.split(b"\0") if path and not derived(os.fsdecode(path))}


def plan(repo, base, refs):
    base = resolve(repo, base)
    selected, deferred, owners = {}, {}, {}
    for ref in refs:
        require(ref not in selected and ref not in deferred, f"repeated ref {ref}")
        head = resolve(repo, ref)
        fork = git(repo, "merge-base", base, head).decode().strip()
        files = paths(repo, fork, head)
        existing = paths(repo, fork, base) | owners.keys()
        conflicts = {path for path in existing if overlap([path], files)}
        if conflicts:
            deferred[ref] = {path: owners.get(path, "base") for path in sorted(conflicts)}
        elif not files:
            deferred[ref] = "no independent source changes"
        else:
            selected[ref] = {"head": head, "fork": fork, "files": sorted(files)}
            owners.update(dict.fromkeys(files, ref))
    return {"base": base, "selected": selected, "deferred": deferred}


def combine(repo, report, scratch):
    git(repo, "clone", "-q", "--shared", "--no-checkout", "--", str(repo), str(scratch))
    git(scratch, "checkout", "--quiet", "--detach", report["base"])
    for change in report["selected"].values():
        patch = git(repo, "--literal-pathspecs", "diff", "--binary", "--no-ext-diff", "--no-renames",
                    change["fork"], change["head"], "--", *change["files"])
        git(scratch, "apply", "--index", "--binary", "-", data=patch)
    env = dict(os.environ, COLDPLATE_CARGO_TIMING="1")
    env.pop("CARGO_TARGET_DIR", None)
    common = Path(git(repo, "rev-parse", "--path-format=absolute", "--git-common-dir").decode().strip())
    locks = common.parent / "internal_use/locks"
    if locks.is_dir():
        env.setdefault("COLDPLATE_CARGO_LOCKS", str(locks))
    for command in ([sys.executable, "tools/regenerate.py"],
                    [sys.executable, "tools/check-changed.py", report["base"]],
                    ["tools/dev", "cargo", "build", "--workspace", "--locked"]):
        subprocess.run(command, cwd=scratch, env=env, check=True)
    for ref, change in report["selected"].items():
        require(resolve(repo, ref) == change["head"], f"{ref} moved during integration")


def run(repo, base, refs, folder, build):
    require(not {"GIT_DIR", "GIT_COMMON_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE"} & os.environ.keys(),
            "unset Git path overrides for an isolated build")
    report = plan(repo, base, refs)
    print(json.dumps(report, indent=2), flush=True)
    if not build:
        return
    require(report["selected"], "no compatible changes")
    start = time.monotonic()
    folder.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder, prefix="combined-") as tmp:
        out = Path(tmp).with_suffix(".json")
        report["status"] = "failed"
        try:
            combine(repo, report, Path(tmp) / "source")
            require(resolve(repo, base) == report["base"], "base moved during integration")
            report["status"] = "passed"
        finally:
            report["seconds"] = round(time.monotonic() - start, 3)
            save(out, report)
            print(out)
    require(not report["deferred"], "some branches were deferred")


def main():
    parser = argparse.ArgumentParser(description="Check compatible trusted local revisions together.")
    parser.add_argument("refs", nargs="+")
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--build", type=Path, metavar="PRIVATE_DIRECTORY")
    args = parser.parse_args()
    run(HERE.parents[1], args.base, args.refs, args.build, bool(args.build))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"combine: {error}")
