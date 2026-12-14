import argparse
import json
import time
import uuid
from collections import defaultdict
from pathlib import Path

from work import KEY, require, save

PAIRS = {"authorised": "approval", "resolved": "conflict", "implemented": "started",
         "merged": "implemented", "released": "started", "abandoned": "started"}


def record(folder, task, event, *, at=None, **fields):
    require(KEY.fullmatch(task), "use a task id")
    folder.mkdir(parents=True, exist_ok=True)
    row = dict(task=task, event=event, at=time.time() if at is None else at, **fields)
    save(folder / (uuid.uuid4().hex + ".json"), row)


def measurements(folder):
    rows = sorted((json.loads(p.read_text()) for p in folder.glob("*.json")), key=lambda row: row["at"])
    starts = {}
    durations = defaultdict(list)
    failed = []
    repeats = []
    assignments = {}
    for row in rows:
        key, event, when = row["task"], row["event"], row["at"]
        if event == "failed":
            failed.append(key)
        if event == "started":
            owner = row.get("owner")
            if key in assignments and assignments[key] != owner:
                repeats.append(key)
            assignments[key] = owner
        if event in PAIRS:
            start = starts.pop((key, PAIRS[event]), None)
            if start is not None:
                durations[event].append({"task": key, "seconds": round(when - start, 3)})
        if event in PAIRS.values():
            starts.setdefault((key, event), when)
        if event in ("released", "abandoned", "merged"):
            for pair in list(starts):
                if pair[0] == key:
                    del starts[pair]
    return {"intervals": dict(durations), "failed_attempts": failed,
            "reassigned_tasks": repeats, "pending": sorted([list(k) for k in starts])}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("task")
    parser.add_argument("event", choices=sorted(set(PAIRS) | set(PAIRS.values()) | {"failed"}))
    args = parser.parse_args()
    record(args.folder, args.task, args.event)
