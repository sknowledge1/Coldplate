import argparse
import contextlib
import fcntl
import hashlib
import json
import os
import shutil
import signal
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

import report as dashboard
from allocation import LIMITS
from assurance import OPERATIONS, git, require
from storage import Store, live, persist, read


def checkout(private, advance=False):
    tree = private / "worktrees/roadmap-nightly"
    require(tree.is_dir() and tree.resolve() == tree, f"missing dedicated checkout at {tree}")
    common = Path(git(tree, "rev-parse", "--path-format=absolute", "--git-common-dir"))
    require(common == private.parent / ".git" and Path(git(tree, "rev-parse", "--show-toplevel")) == tree,
            "expected a linked checkout of this repository")
    require(not git(tree, "branch", "--show-current"), "detach the nightly checkout")
    head = git(tree, "rev-parse", "HEAD")
    base = git(tree, "rev-parse", "refs/remotes/origin/main")
    operations = Path(git(tree, "rev-parse", "--absolute-git-dir"))
    require(not any((operations / name).exists() for name in OPERATIONS), "unfinished nightly Git operation")
    require(not git(tree, "status", "--porcelain"), "nightly checkout is dirty")
    if advance and head != base:
        require(git(tree, "merge-base", head, base) == head, "nightly revision diverged")
        git(tree, "switch", "--no-overwrite-ignore", "--detach", base)
        return checkout(private)
    require(head == base, "update nightly checkout to origin/main")
    return tree, head


def free_space(tree):
    reserve = LIMITS["minimum_free_gib"]
    require(shutil.disk_usage(tree).free >= reserve * 1024**3, f"nightly needs {reserve} GiB free")


def plan(private, tree, day, output):
    suite = private / "tests/customer_uses/verify.py"
    visual = tree / "tools/verify/visual.py"
    fuzz = tree / "tools/verify/fuzz.py"
    approved = private / "tests/verification/visual/approved"
    for script in (suite, visual, fuzz, tree / "tools/dev"):
        require(script.is_file() and script.resolve() == script, f"missing or linked {script}")
    for tool in ("bwrap", "xvfb-run", "distrobox"):
        require(shutil.which(tool), f"missing {tool}")
    require(approved.is_dir() and any(approved.glob("*.png")), f"missing reviewed demo frames at {approved}")
    require((private / "locks").is_dir(), "missing shared build locks")
    free_space(tree)
    py = [sys.executable, "-B"]
    family = ("quadro", "d5next", "highflow", "aquaero")[day.toordinal() % 4]
    target = ("request", "reports", "setting_text", "backup", "page")[day.toordinal() % 5]
    visual_run = output / "visual"
    return {
        "workflows": [*py, str(suite), "--worktree", str(tree), "--tier", "review", "--theme", "both",
                      "--case", "pair", "--case", "recovery", "--case", "faults", "--case", family],
        "visual": ["xvfb-run", "-a", "-s", "-screen 0 1600x1000x24 -nolisten tcp",
                   *py, str(visual), str(visual_run / "candidate"),
                   "--capture", "target/debug/coldplate", "--with-german",
                   "--base", str(approved), "--output", str(visual_run / "review")],
        "fuzz": [*py, str(fuzz), "parser", "--fresh", "--jobs", "1", "--target", target],
    }


def require_build(private, tree, head, log):
    runs = f"{private}/tests/customer_uses/results/verify/"
    folders = [line for line in log.read_text(errors="replace").splitlines() if line.startswith(runs)]
    require(folders, "no run folder in the log")
    result = read(Path(folders[-1]) / "result.json")
    require(result["source"]["head"] == head, "the run tested another revision")
    builds = [row["status"] for row in result["outcomes"] if row["id"] == "build"]
    require(builds == ["passed"], "its build did not pass")
    window = (tree / "target/debug/coldplate").read_bytes()
    require(hashlib.sha256(window).hexdigest() == result["binaries"]["coldplate"], "the window was built again since")


def record_visual(private, output, head):
    folder = output / "visual"
    frames = read(folder / "review/review.json")
    sys.path.insert(0, str(private / "tests/customer_uses"))
    try:
        from shots import inspect_visual
    finally:
        sys.path.pop(0)
    persist(folder / "inspection.json", dict(head=head, frames={}, reviewed={}))
    if any(row["issues"] == ["unexpected pixels or colours"] for row in frames.values()):
        inspect_visual(private / "tests/verification/visual/approved", folder, frames, head)
        require(read(folder / "inspection.json")["head"] == head, "wrong visual revision")
    persist(output / "result.json", dict(source=dict(head=head)))


def authority(folder):
    state = read(folder / "state.json")
    require(state["status"] == "running" and not (folder / "STOP").exists(), "nightly paused or stopped")
    require(type(state["epoch"]) is int, "missing campaign epoch")
    return state


def developing(state):
    lease = state.get("lease")
    return lease and lease["until"] > time.time() or live(state, time.time())


def pending(folder, now):
    nightly = folder / "nightly"
    request = read(nightly / "request.json", {})
    day = datetime.fromtimestamp(now, timezone.utc).date().isoformat()
    if request.get("day") != day or (nightly / f"{day}.json").exists():
        return False
    state = read(folder / "state.json")
    return (state["status"] == "running" and not (folder / "STOP").exists()
            and request.get("status") == "queued" and request.get("epoch") == state["epoch"])


def execute(command, tree, path, guard):
    env = dict(os.environ, CARGO_NET_OFFLINE="true", RUSTUP_AUTO_INSTALL="0", CARGO_BUILD_JOBS="2",
               COLDPLATE_CARGO_MAX_SLOTS="1", COLDPLATE_CARGO_LEAN="1", COLDPLATE_CARGO_TIMING="1",
               CARGO_INCREMENTAL="0")
    for key in ("CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "COLDPLATE_CARGO_LOCKS"):
        env.pop(key, None)
    if command[0] == "xvfb-run":
        env.update(LIBGL_ALWAYS_SOFTWARE="1", DBUS_SESSION_BUS_ADDRESS="unix:path=/dev/null")
    with path.open("xb") as log:
        guard()
        child = subprocess.Popen(command, cwd=tree, env=env, start_new_session=True,
                                 stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
        try:
            while child.poll() is None:
                guard()
                with contextlib.suppress(subprocess.TimeoutExpired):
                    child.wait(timeout=0.5)
            guard()
            return child.returncode
        finally:
            if child.returncode is None:
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(child.pid, signal.SIGTERM)
                    time.sleep(0.25)
                    os.killpg(child.pid, signal.SIGKILL)
                child.wait()


def retire_abandoned(receipt):
    prior = read(receipt, {})
    if prior.get("status") != "running":
        return False
    prior.update(status="interrupted", reason="lost the nightly runner")
    for step in prior.get("steps", {}).values():
        if step.get("status") == "running":
            step["status"] = "interrupted"
    persist(receipt, prior)
    return True


def run(private, day, enabled):
    folder = private / "tools/streams/campaign"
    nightly = folder / "nightly"
    output = nightly / day.isoformat()
    receipt = output.with_suffix(".json")
    if not enabled:
        tree, head = checkout(private)
        return dict(head=head, plan=plan(private, tree, day, output))
    nightly.mkdir(mode=0o700, exist_ok=True)
    with (nightly / "nightly.lock").open("a") as lock:
        request = nightly / "request.json"
        queued = None
        with Store(folder.parent).locked():
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            state = authority(folder)
            epoch = state["epoch"]
            if developing(state) and not receipt.exists():
                queued = dict(status="queued", day=day.isoformat(), epoch=epoch)
                persist(request, queued)
        if queued:
            dashboard.refresh(folder.parent)
            return queued
        if receipt.exists():
            if retire_abandoned(receipt):
                dashboard.refresh(folder.parent)
            raise ValueError(f"already attempted today, see {receipt}")
        start = time.monotonic()
        report = dict(status="running", epoch=epoch, day=day.isoformat(), steps={})

        def save():
            report["seconds"] = round(time.monotonic() - start, 2)
            persist(receipt, report)
            dashboard.refresh(folder.parent)

        def guard():
            current = authority(folder)
            require(current["epoch"] == epoch, "campaign changed")
            require(not developing(current), "development cycle active")
            free_space(private)

        try:
            save()
            request.unlink(missing_ok=True)
            guard()
            tree, head = checkout(private, advance=True)
            report["head"] = head
            commands = plan(private, tree, day, output)
            require(commands, "no nightly checks configured")
            output.mkdir(mode=0o700)
            for name, command in commands.items():
                require(checkout(private) == (tree, head), "nightly revision changed")
                log = output / f"{name}.log"
                if name == "visual" and report["steps"].get("workflows", {}).get("code"):
                    try:
                        require_build(private, tree, head, output / "workflows.log")
                    except (OSError, LookupError, TypeError, ValueError) as error:
                        report["steps"][name] = dict(
                            status="skipped", reason=f"workflows left no proven build of this revision: {error}")
                        continue
                step = dict(status="running", command=command, log=str(log))
                report["steps"][name] = step
                save()
                code = execute(command, tree, log, guard)
                result = dict(code=code, status="passed" if code == 0 else "blocked" if code == 2 else "failed")
                if name == "visual" and (output / "visual/review/review.json").is_file():
                    require(checkout(private) == (tree, head), "nightly revision changed")
                    try:
                        record_visual(private, output, head)
                    except Exception as error:
                        result.update(status="blocked", reason=f"could not record the picture review: {error}")
                step.update(result)
            require(checkout(private) == (tree, head), "nightly revision changed")
            guard()
            statuses = {step["status"] for step in report["steps"].values()}
            report["status"] = "failed" if "failed" in statuses else "passed" if statuses == {"passed"} else "blocked"
        except (OSError, KeyError, ValueError, ImportError, KeyboardInterrupt) as error:
            status = "timeout" if isinstance(error, TimeoutError) else "blocked"
            report.update(status=status, reason=str(error) or "nightly interrupted")
            for step in report["steps"].values():
                if step["status"] == "running":
                    step["status"] = status
        finally:
            save()
        return report


def interrupt(signum, frame):
    raise KeyboardInterrupt


def main():
    parser = argparse.ArgumentParser(description="Preview the isolated nightly checks or run them once per UTC day.")
    parser.add_argument("--run", action="store_true")
    args = parser.parse_args()
    signal.signal(signal.SIGTERM, interrupt)
    common = git(Path(__file__).resolve().parent, "rev-parse", "--path-format=absolute", "--git-common-dir")
    result = run(Path(common).parent / "internal_use", datetime.now(timezone.utc).date(), args.run)
    print(json.dumps(result, indent=2))
    if not args.run or result["status"] in ("passed", "queued"):
        return 0
    return 2 if result["status"] == "blocked" else 1


if __name__ == "__main__":
    os.umask(0o077)
    try:
        sys.exit(main())
    except (KeyError, OSError, ValueError) as error:
        sys.exit(f"nightly: {error}")
