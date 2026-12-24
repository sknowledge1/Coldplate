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
    return {key: {"priority": priority(t)} for key, t in tasks.items() if eligible(t)}


def approved(task, entry):
    return (eligible(task) and entry
            and type(entry["priority"]) is int and 0 <= entry["priority"] < len(POLICY["priorities"]))


def in_mode(task, rank, mode):
    if mode.get("resource") and task.get("resource", "build") != mode["resource"]:
        return False
    return (not ("streams" in mode or "priorities" in mode)
            or rank in mode.get("priorities", ()) or task["stream"] in mode.get("streams", ()))


def ranked(tasks, queue, approvals, state, chained=False):
    mode = POLICY["modes"][state["mode"]]
    candidates = []
    for position, key in enumerate([*queue.get("ready", []), *(queue.get("blocked", {}) if chained else ())]):
        task = tasks.get(key)
        entry = approvals.get(key)
        if not task or key in state["jobs"] or key in queue.get("claims", {}) or not approved(task, entry):
            continue
        if task["blockers"] or not chained and any(tasks.get(k, {}).get("status") != "done" for k in task["requires"]):
            continue
        if in_mode(task, entry["priority"], mode):
            candidates.append((entry.get("first") is not True, entry["priority"], position, key))
    return [key for *_, key in sorted(candidates)]


def related(task, other):
    return (task.get("resource", "build") == other.get("resource", "build") == "build"
            and all(task.get(k) == other.get(k) for k in ("stream", "product", "area"))
            and work.overlap(task["paths"], other["paths"]))


def unmet(tasks, key, group):
    return [k for k in tasks[key]["requires"] if tasks[k]["status"] != "done" and k not in group]


def resumable(state, tasks, key):
    job = state.get("waiting", {}).get(key)
    if not job or job["scope"] != identity(work.reserved(tasks[key], job)):
        return False
    if "bundle" in job:
        return not any(j["owner"] == job["owner"] and j["phase"] not in FINISHED for j in state["jobs"].values())
    archive = ((j.get("task"), j) for j in state.get("archive", []))
    others = [*state["jobs"].items(), *state["waiting"].items(), *archive]
    return not any(k != key and j.get("owner") == job["owner"] for k, j in others)


def returning(tasks, pool, state, key, active):
    waiting = state.get("waiting", {})
    lead = waiting.get(key, {})
    group = []
    for k in lead.get("bundle", []):
        job = waiting.get(k, {})
        if (k in pool and all(job.get(f) == lead[f] for f in ("owner", "branch")) and key in job.get("bundle", ())
                and resumable(state, tasks, k) and not unmet(tasks, k, group)
                and not any(work.overlap(t["paths"], work.reserved(tasks[k], job)["paths"]) for t in active)):
            group.append(k)
    return group


def bundles(tasks, queue, approvals, state, slots):
    limits = LIMITS | POLICY["modes"][state["mode"]]
    claims = queue["claims"].values()
    running = [t for t in tasks.values() if t["status"] == "active"]
    held = [*{v["owner"]: v["task"] for v in claims}.values(), *running]
    active = [*(work.reserved(v["task"], v) for v in claims), *running]
    seats = limits["workers"] - len(held)
    builds = min(slots, limits["builds"] - sum(t.get("resource", "build") == "build" for t in held))
    order = ranked(tasks, queue, approvals, state)
    pool = ranked(tasks, queue, approvals, state, chained=True)
    waiting = state.get("waiting", {})
    reservations = {k: work.reserved(tasks[k], waiting[k]) if resumable(state, tasks, k) else tasks[k] for k in pool}
    selected = []
    for key in order:
        if len(selected) >= seats:
            break
        task = tasks[key]
        build = task.get("resource", "build") == "build"
        if build and builds <= 0:
            continue
        if any(work.overlap(t["paths"], reservations[key]["paths"]) for t in active):
            continue
        group = returning(tasks, pool, state, key, active) or [key]
        task = tasks[group[0]]
        grown = "pr" not in waiting.get(group[0], {})
        while grown:
            grown = False
            for other in pool:
                if (len(group) < limits["bundle"] and other not in group
                        and not {"pr", "path"} & set(waiting.get(other, {}))
                        and related(task, tasks[other]) and not unmet(tasks, other, group)
                        and not any(work.overlap(t["paths"], reservations[other]["paths"]) for t in active)):
                    group.append(other)
                    grown = True
        active += [reservations[k] for k in group]
        builds -= int(build)
        selected.append(group)
    return selected


def select(tasks, queue, approvals, state, slots):
    return [key for group in bundles(tasks, queue, approvals, state, slots) for key in group]
