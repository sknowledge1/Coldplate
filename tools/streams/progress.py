import argparse
import json
import math
import re
import statistics
from datetime import datetime
from pathlib import Path

from ledger import measurements
from work import index, require, save

WORKFLOWS = {"pair", "legacy", "recovery", "ramp", "missing", "spike", "constant", "walk",
             "patterns", "highflow", "quadro", "d5next", "aquaero", "negative", "windows"}


def unique(records):
    by_id = {}
    for row in records:
        key = row["id"]
        require(key and row.get("evidence"), f"cite evidence for {key}")
        require(by_id.setdefault(key, row) == row, f"contradictory evidence for {key}")
    return list(by_id.values())


def seconds(value):
    require(type(value) in (float, int) and math.isfinite(value) and value >= 0, "invalid duration")
    return value


def workflows(folder):
    results = {}
    if folder:
        require(folder.is_dir(), f"no journey evidence directory {folder}")
        for path in sorted(folder.glob("*/result.json")):
            run = json.loads(path.read_text())
            if run.get("status") != "passed":
                continue
            for step in run["outcomes"]:
                name = re.sub("-(dark|light)$", "", step["id"])
                if step["status"] == "passed" and name in WORKFLOWS:
                    results.setdefault(name, set()).add(run["source"]["head"])
    return {name: sorted(heads) for name, heads in sorted(results.items())}


def summary(graph, evidence, journeys, logs, combined):
    tasks = index(graph["tasks"])
    checked = [t["id"] for t in tasks.values()
               if t.get("kind") == "feature" and t["hardware"] == "verified" and t["status"] == "done"]
    waiting = [t["id"] for t in tasks.values() if t["status"] == "open"
               and set(t["blockers"]) == {"hardware"}
               and all(tasks[k]["status"] == "done" for k in t["requires"])]
    elapsed = {}
    for row in unique(evidence["devices"]):
        start, end = (datetime.fromisoformat(row[k]) for k in ("start", "end"))
        require(start.tzinfo and end.tzinfo, "use times with offsets")
        elapsed[row["id"]] = seconds((end - start).total_seconds())
    verified = unique(evidence["settings"])
    for row in verified:
        require(re.match(r"^(seen|measured|verified)\b", row["protocol"], re.I),
                f"unverified behaviour for {row['id']}")
        require(any(detail["feature"] == row["feature"] and detail["protocol"] == row["protocol"]
                    for detail in graph["families"][row["family"]]), f"refresh evidence for {row['id']}")
    loss = {"build": [], "integration": [], "duplication": []}
    for event in unique(evidence["loss"]):
        loss[event["category"]].append(seconds(event["seconds"]))
    commands, waits = [], []
    for log in sorted({p.resolve() for p in logs}):
        text = log.read_text()
        commands.extend(map(float, re.findall(r"tools/dev: command ([0-9.]+)s after admission", text)))
        waits.extend(map(float, re.findall(r"tools/dev: waited ([0-9.]+)s for a Cargo slot", text)))
    trials = [json.loads(path.read_text()) for path in sorted({p.resolve() for p in combined})]
    require(all(row["status"] in ("passed", "failed") for row in trials), "incomplete integration record")
    completed = workflows(journeys)
    return {
        "source": graph.get("source"),
        "completed_workflows": len(completed), "passing_revisions": completed,
        "device_elapsed_seconds": elapsed,
        "median_device_seconds": statistics.median(elapsed.values()) if elapsed else None,
        "protocol_settings": [row["id"] for row in verified],
        "hardware_verified": sorted(checked), "hardware_only_blockers": sorted(waiting),
        "recorded_loss_seconds": {k: round(sum(v), 3) if v else None for k, v in loss.items()},
        "cargo_wait_seconds": round(sum(waits), 3) if waits else None,
        "cargo_execution_seconds": round(sum(commands), 3) if commands else None,
        "combined_seconds": [seconds(row["seconds"]) for row in trials],
        "failed_integrations": sum(row["status"] == "failed" for row in trials),
    }


def main():
    parser = argparse.ArgumentParser(description="Summarise verified outcomes and recorded delays.")
    parser.add_argument("graph", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("--journeys", type=Path)
    parser.add_argument("--cargo-log", action="append", type=Path, default=[])
    parser.add_argument("--combined", action="append", type=Path, default=[])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    report = summary(json.loads(args.graph.read_text()), json.loads(args.evidence.read_text()),
                     args.journeys, args.cargo_log, args.combined)
    report["development"] = measurements(args.graph.parent / "events")
    if args.output:
        save(args.output, report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
