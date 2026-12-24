import argparse
import fcntl
import graphlib
import importlib.util
import json
import os
import re
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
AREAS = json.loads((HERE / "areas.json").read_text())
KEY = re.compile(r"[a-z0-9][a-z0-9._-]*")
LISTS = ("paths", "requires", "blockers", "missing", "acceptance")
TEXT = ("title", "knowledge", "simulation", "hardware", "implementation")


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def capacity():
    sys.path.insert(0, str(HERE.parent))
    spec = importlib.util.spec_from_file_location("slots", HERE.parent / "cargo-slots.py")
    slots = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(slots)
    cpus = {f"cpu{number}" for number in os.sched_getaffinity(0)}
    before = slots.cpu_times(cpus)
    time.sleep(0.25)
    idle = slots.idle_cpus(before, slots.cpu_times(cpus))
    available, _ = slots.memory()
    reserve = slots.setting("COLDPLATE_CARGO_RESERVE_GIB", slots.RESERVE_GIB, 0) * slots.KIB_PER_GIB
    cost = slots.setting("COLDPLATE_CARGO_BUILD_GIB", slots.WINDOW_GIB, 1) * slots.KIB_PER_GIB
    cores = min(len(cpus), 2)
    return max(0, min((available - reserve) // cost, int((idle + 0.25 * cores) / cores),
                      slots.setting("COLDPLATE_CARGO_MAX_SLOTS", len(cpus), 1)))


def index(tasks):
    records = {}
    for task in tasks:
        key = task["id"]
        require(KEY.fullmatch(key) and key not in records, f"bad or repeated id {key}")
        require(task["stream"] in AREAS, f"{key}: unknown stream")
        require(task["status"] in ("open", "active", "done", "excluded"), f"{key}: bad status")
        require(type(task["value"]) is int and 1 <= task["value"] <= 100, f"{key}: bad value")
        for field in TEXT:
            require(isinstance(task[field], str) and task[field].strip(), f"{key}: missing {field}")
        for field in LISTS:
            items = task[field]
            require(isinstance(items, list) and all(isinstance(x, str) and x.strip() for x in items),
                    f"{key}: bad {field}")
        require(task["acceptance"] and task["paths"], f"{key}: supply acceptance and paths")
        require(task.get("resource", "build") in ("build", "desk"), f"{key}: unknown resource")
        for target in task["paths"]:
            path, sep, part = target.partition("#")
            require(path and (not sep or KEY.fullmatch(part)), f"{key}: bad reservation")
            require(not path.startswith("/") and ".." not in Path(path).parts
                    and str(Path(path)) == path.rstrip("/") and path != ".", f"{key}: bad path {path}")
        require(task["status"] != "excluded" or not task["requires"], f"{key}: excluded prerequisite")
        records[key] = task
    for key, task in records.items():
        require(set(task["requires"]) <= records.keys(), f"{key}: missing prerequisite")
    tuple(graphlib.TopologicalSorter({k: t["requires"] for k, t in records.items()}).static_order())
    return records


def overlap(first, second):
    for left in first:
        for right in second:
            a, _, x = left.partition("#")
            b, _, y = right.partition("#")
            if Path(a) == Path(b):
                if not x or not y or x == y:
                    return True
            elif Path(a) in Path(b).parents or Path(b) in Path(a).parents:
                return True
    return False


def pending(records, claims, key):
    owner = claims.get(key, {}).get("owner")
    return [k for k in records[key]["requires"] if records[k]["status"] != "done"
            and not (owner and claims.get(k, {}).get("owner") == owner)]


def reserved(task, assignment):
    if not assignment.get("extra_paths"):
        return task
    return dict(task, paths=task["paths"] + assignment["extra_paths"])


def schedule(records, previous, slots, owners=None, desk=2, limit=None):
    claims = dict(previous.get("claims", {}))
    active = [t for t in records.values() if t["status"] == "active"]
    for key, claim in claims.items():
        require(key in records and claim["task"] == records[key], f"release stale assignment {key}")
        require(not pending(records, claims, key), f"release assignment with changed prerequisites {key}")
        active.append(reserved(records[key], claim))
    needed = {}
    ready = []
    blocked = {}
    for key, task in records.items():
        if task["status"] != "open":
            continue
        waiting = pending(records, claims, key)
        if waiting or task["blockers"]:
            blocked[key] = {"requires": waiting, "blockers": task["blockers"]}
            if len(waiting) == 1 and not task["blockers"]:
                target = waiting[0]
                needed[target] = needed.get(target, 0) + 1
        elif key not in claims:
            ready.append(key)
    ready.sort(key=lambda k: (-records[k]["value"], -needed.get(k, 0), k))
    free = {"build": slots, "desk": desk}
    for item in active:
        free[item.get("resource", "build")] -= 1
    selected = []
    busy = {entry["owner"] for entry in claims.values()}
    for key in ready:
        if limit is not None and len(active) >= limit:
            break
        task = records[key]
        stream = task["stream"]
        resource = task.get("resource", "build")
        if free[resource] <= 0:
            continue
        candidates = owners.get(stream, []) if owners is not None else []
        if isinstance(candidates, str):
            candidates = [candidates]
        owner = next((name for name in candidates if name not in busy), None)
        if owners is not None and owner is None:
            continue
        if any(overlap(task["paths"], t["paths"]) for t in active):
            continue
        free[resource] -= 1
        selected.append(key)
        active.append(task)
        if owners is not None:
            claims[key] = {"owner": owner, "task": task}
            busy.add(owner)
    old = previous.get("blocked", {})
    newly = [k for k in ready if k in old]
    if owners is not None:
        ready = [key for key in ready if key not in claims]
    return {"ready": ready, "blocked": blocked, "newly_unblocked": newly,
            "capacity": slots, "desk_capacity": desk, "selected": selected, "claims": claims}


def save(path, data):
    with tempfile.NamedTemporaryFile("w", dir=path.parent, delete=False) as out:
        json.dump(data, out, indent=2, ensure_ascii=False)
        out.write("\n")
    os.replace(out.name, path)


def main():
    parser = argparse.ArgumentParser(description="Rank work and reserve independent assignments.")
    parser.add_argument("graph", type=Path)
    parser.add_argument("--slots", type=int)
    parser.add_argument("--desk", type=int, default=2)
    actions = parser.add_mutually_exclusive_group()
    actions.add_argument("--assign", nargs="+", metavar="STREAM=OWNER")
    actions.add_argument("--release", nargs="+", metavar="TASK")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    from ledger import record
    events = args.graph.parent / "events"
    path = args.graph.with_suffix(".queue.json")
    require(path != args.graph, "bad graph path")
    with path.with_suffix(".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        records = index(json.loads(args.graph.read_text())["tasks"])
        previous = json.loads(path.read_text()) if path.exists() else {}
        if args.release:
            for key in args.release:
                del previous["claims"][key]
            save(path, previous)
            for key in args.release:
                record(events, key, "released")
        owners = None
        if args.assign:
            owners = {}
            for pair in args.assign:
                stream, _, owner = pair.partition("=")
                require(stream in AREAS and owner.strip(), pair)
                owners.setdefault(stream, []).append(owner.strip())
        slots = capacity()
        if args.slots is not None:
            require(args.slots >= 0, "negative slots")
            slots = min(slots, args.slots)
        require(args.desk >= 0, "negative desk slots")
        result = schedule(records, previous, slots, owners, args.desk, args.slots)
        save(path, result)
        if owners is not None:
            for key in result["selected"]:
                record(events, key, "started", owner=result["claims"][key]["owner"])
    if args.json:
        print(json.dumps(result, indent=2))
    else:
        print(f"{len(records)} tasks, {len(result['ready'])} ready, {len(result['blocked'])} blocked")
        for name in ("newly_unblocked", "selected"):
            for key in result[name]:
                print(name, key, records[key]["stream"], records[key]["title"])
        for key, claim in result["claims"].items():
            print("assigned", key, claim["owner"])


if __name__ == "__main__":
    try:
        main()
    except (OSError, KeyError, ValueError, TypeError) as error:
        sys.exit(f"work: {error}")
