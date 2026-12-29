import argparse
import fcntl
import os
import runpy
import subprocess
import sys
import tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import proof

ROOT = proof.ROOT
BUDGET = {"edit": 15, "pr": 60, "parser": 240, "manual": 1800}
TARGETS = [row["name"] for row in tomllib.loads((ROOT / "fuzz/Cargo.toml").read_text())["bin"]]
SHARED = ("crates/coldplate-proto/", "crates/coldplate-ipc/", "crates/coldplate-i18n/")
SOCKET = "crates/coldplate-ipc/src/messages/"


def affected(files):
    selected = set()
    critical = set()
    for path in files:
        if path.startswith("fuzz/fuzz_targets/") and Path(path).stem in TARGETS:
            selected.add(Path(path).stem)
        elif path.startswith("crates/coldplate-ui/src/pages/"):
            critical.add("page")
        elif path.startswith(SHARED) and not path.startswith(SOCKET):
            selected.update(TARGETS)
            critical.update(name for name in TARGETS if name != "page")
        elif path.startswith("fuzz/") or path in ("Cargo.lock", "Cargo.toml", "rust-toolchain.toml"):
            selected.update(TARGETS)
    return selected | critical, critical


def budget(tier, target, critical):
    return BUDGET["parser" if tier == "pr" and target in critical else tier]


def campaign(target, seconds, directory, machine, fresh, thorough=False):
    base = directory / "fuzz" / target
    corpus = base / "corpus"
    failures = base / "failures"
    for folder in (corpus, failures):
        folder.mkdir(parents=True, exist_ok=True)
    command = ["tools/dev", "cargo", "+nightly", "fuzz", "run", target]
    env = dict(os.environ, COLDPLATE_CARGO_TIMING="1")
    if not thorough:
        env["ASAN_OPTIONS"] = ":".join(filter(None, ["quarantine_size_mb=32", env.get("ASAN_OPTIONS")]))
    with (base / "run.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        old = ROOT / "fuzz/artifacts" / target
        cases = sorted(p for folder in (failures, old) for p in folder.glob("*") if p.is_file())
        for path in cases:
            subprocess.run([*command, str(path), "--", "-runs=1"], cwd=ROOT, check=True, env=env)
        seeds = ROOT / "fuzz/corpus" / target
        run = [*command, str(corpus)]
        if seeds.is_dir() and any(seeds.iterdir()):
            run.append(str(seeds.relative_to(ROOT)))
        run.extend(["--", f"-artifact_prefix={failures}/", f"-max_total_time={seconds}"])

        def identity():
            extra = [*cases, *seeds.glob("*"), ROOT / "fuzz/Cargo.lock", Path(__file__)]
            return proof.key([*run, env.get("ASAN_OPTIONS", "")], {}, {}, machine, extra)

        def execute():
            return subprocess.run(run, cwd=ROOT, env=env).returncode

        return proof.cached(directory, run, identity, execute, fresh)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("tier", choices=BUDGET)
    parser.add_argument("--target", choices=TARGETS, action="append")
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--fresh", action="store_true")
    parser.add_argument("--seconds", type=int, help="time per target for a manual run")
    parser.add_argument("--storage", type=Path)
    args = parser.parse_args()
    if args.seconds is not None and (args.tier != "manual" or args.seconds < 1):
        parser.error("custom seconds must be positive and for manual runs")
    if args.jobs < 1:
        parser.error("jobs must be positive")
    changes = runpy.run_path(str(ROOT / "tools/check-changed.py"))
    files = [] if args.target else changes["changed_files"](args.base)
    selected, critical = affected(files)
    long_run = args.tier == "manual"
    tasks = set(args.target or (TARGETS if long_run else selected))
    direct = {Path(p).stem for p in files if p.startswith("fuzz/fuzz_targets/")}
    order = sorted(tasks, key=lambda name: (name not in direct, name not in critical, name))
    plan = [(target, args.seconds or budget(args.tier, target, critical)) for target in order]
    for target, seconds in plan:
        print(target, seconds, "seconds", flush=True)
    if not plan or args.list:
        return 0
    store = args.storage.resolve() if args.storage else proof.home()
    if store is None:
        parser.error("supply a private --storage directory")
    machine = proof.environment(nightly=True)
    with ThreadPoolExecutor(max_workers=min(args.jobs, len(plan))) as workers:
        results = list(workers.map(lambda task: campaign(*task, store, machine, args.fresh or long_run, long_run), plan))
    return int(any(results))


if __name__ == "__main__":
    sys.exit(main())
