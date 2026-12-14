import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "streams"))
import work

POLICY = json.loads((HERE / "mandate.json").read_text())
LIMITS = POLICY["limits"]
FINISHED = {"observed", "merged", "blocked"}
FORBIDDEN = {"firmware update", "firmware upgrade", "factory reset"}


def identity(task):
    fields = {key: task.get(key) for key in (
        "id", "kind", "title", "product", "area", "paths", "resource", "stream", "requires", "next_action", "acceptance"
    )}
    return hashlib.sha256(json.dumps(fields, sort_keys=True).encode()).hexdigest()


def priority(task):
    if task["implementation"] == "Not Working":
        return 1
    if task["kind"] == "plan":
        return 3 if task["stream"] in ("definitions", "service", "integration") else 2
    if task["implementation"] == "Testing":
        return 4
    return 5 if task.get("level") in ("Identify", "Listed") else 4


def eligible(task):
    return (task["status"] == "open" and task["kind"] in ("feature", "plan")
            and str(task.get("area", "")).casefold() not in FORBIDDEN
            and task["implementation"] != "N/A")


def scope(tasks):
    return {key: {"identity": identity(t), "priority": priority(t)}
            for key, t in tasks.items() if eligible(t)}


def approved(task, entry):
    return (eligible(task) and entry and entry["identity"] == identity(task)
            and type(entry["priority"]) is int and 0 <= entry["priority"] < len(POLICY["priorities"]))


def in_mode(task, rank, mode):
    if mode.get("resource") and task.get("resource", "build") != mode["resource"]:
        return False
    return (not ("streams" in mode or "priorities" in mode)
            or rank in mode.get("priorities", ()) or task["stream"] in mode.get("streams", ()))


def ranked(tasks, queue, approvals, state):
    mode = POLICY["modes"][state["mode"]]
    candidates = []
    for position, key in enumerate(queue.get("ready", [])):
        task = tasks.get(key)
        entry = approvals.get(key)
        if not task or key in state["jobs"] or key in queue.get("claims", {}) or not approved(task, entry):
            continue
        if task["blockers"] or any(tasks.get(k, {}).get("status") != "done" for k in task["requires"]):
            continue
        if in_mode(task, entry["priority"], mode):
            candidates.append((entry.get("first") is not True, entry["priority"], position, key))
    return [key for *_, key in sorted(candidates)]


def select(tasks, queue, approvals, state, slots):
    limits = LIMITS | POLICY["modes"][state["mode"]]
    active = [v["task"] for v in queue["claims"].values()]
    active += [t for t in tasks.values() if t["status"] == "active"]
    seats = limits["workers"] - len(active)
    builds = min(slots, limits["builds"]) - sum(t.get("resource", "build") == "build" for t in active)
    selected = []
    for key in ranked(tasks, queue, approvals, state):
        if len(selected) >= seats:
            break
        task = tasks[key]
        build = task.get("resource", "build") == "build"
        if build and builds <= 0:
            continue
        if any(work.overlap(t["paths"], task["paths"]) for t in active):
            continue
        active.append(task)
        builds -= int(build)
        selected.append(key)
    return selected
