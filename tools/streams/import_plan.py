import argparse
import hashlib
import json
import re
from collections import defaultdict
from pathlib import Path

from work import index, require, save

SKIP = {"Firmware update", "Factory reset"}
EMPTY = {"", "no", "none", "n/a", "—", "–", "-"}
GROUPS = {
    "octo": "octo-quadro", "quadro": "octo-quadro", "aquaero": "aquaero",
    "d5next": "d5-aquastream", "aquastream": "d5-aquastream", "leakshield": "d5-aquastream",
    "farbwerk360": "lighting", "farbwerk-rgb": "lighting", "vision": "lighting",
}
PHASES = ["definitions", "service", "octo-quadro", "lighting", "d5-aquastream",
          "aquaero", "remaining", "regression"]


def slug(text):
    return re.sub("[^a-z0-9]+", "-", text.lower()).strip("-")


def details(path):
    rows = []
    table = False
    for number, line in enumerate(path.read_text().splitlines(), 1):
        if line.startswith("| Area | Feature |"):
            columns = [x.strip() for x in line.strip("|").split("|")]
            require(len(columns) == 9 and columns[3] == "Protocol" and columns[5:8] == ["Window", "Demo", "Tested"],
                    f"{path}:{number}: unexpected evidence columns")
            table = True
            continue
        if table and not line.startswith("|"):
            break
        if not table or re.fullmatch(r"[| :\-]+", line):
            continue
        cells = [x.strip() for x in re.split(r"(?<!\\)\|", line)[1:-1]]
        require(len(cells) == 9, f"{path}:{number}: expected nine columns")
        fields = ("area", "feature", "reference", "protocol", "cli", "window", "demo", "tested", "gap")
        rows.append(dict(zip(fields, cells), source=f"{path.name}#L{number}"))
    require(rows, f"{path}: no feature table")
    return rows


def task(key, title, stream, paths, **fields):
    return dict(id=key, title=title, stream=stream, paths=paths, **{
        "status": "open", "requires": [], "blockers": [], "missing": [], "value": 50,
        "simulation": "unknown", "hardware": "unknown", "implementation": "unreviewed",
        "knowledge": "Review the referenced plan.", "acceptance": [title], **fields,
    })


def actions(plan, checks):
    phase = None
    for line in plan.splitlines():
        if match := re.match(r"### (\d+)\. ", line):
            phase = int(match[1])
        if line.startswith("## "):
            phase = None
        if phase is None or not (match := re.match(r"- \[([ xX])\] (.+)", line)):
            continue
        require(phase < len(PHASES), f"unknown phase {phase}")
        text, name = re.fullmatch(r"(.+?)(?: \{#([a-z0-9._-]+)\})?", match[2].rstrip()).groups()
        title = text.split(" [")[0].strip()
        key = name or f"phase-{phase}-{hashlib.sha256(title.encode()).hexdigest()[:12]}"
        done = match[1] != " "
        yield task(key, title, PHASES[phase], [f"phase/{phase}"],
                   status="done" if done else "open", implementation="complete" if done else "planned",
                   knowledge=text, missing=[] if done else [title],
                   acceptance=[title, *checks], value=70, kind="plan", blockers=[] if done else ["scope"])


def graph(values, tracker, folder, overrides):
    require(len(values) >= 3, "missing product rows")
    headers = values[1]
    require(all(row == headers for row in values if row and row[0] == "Product"), "headers differ")
    require(headers[0] == "Product" and headers[-1] == "Notes" and len(set(headers)) == len(headers)
            and set(headers) >= SKIP | {"Detected", "Sensor readings", "Save to device"}, "unexpected matrix headers")
    products = {}
    for match in re.finditer(r"^\| (\d+) \| \[(.+?)\]\(../parity/matrix/([a-z0-9-]+)\.md\) \| (.+?) \| (.+?) \| (.*) \|$", tracker, re.M):
        row, name, family, phase, level, note = match.groups()
        require(int(row) not in products, f"duplicate tracker row {row}")
        products[int(row)] = (name, family, phase, level, note)
    all_rows = {n for n, row in enumerate(values, 1) if row and row[0] and len(row) > 1 and row[0] != "Product"}
    require(products and products.keys() == all_rows, "product inventory and tracker differ")
    groups = {f: details(folder / (f + ".md")) for f in sorted({v[1] for v in products.values()})}
    checks = [f"{area} — {text}" for area, text in re.findall(r"^\| (Window|Target|Feedback|Recovery|Delivery) \| (.*?) \|$", tracker, re.M)]
    checks = list(dict.fromkeys(check for check in checks if check != "Window — Meaning"))
    tasks = list(actions(tracker, checks))
    by_area = defaultdict(list)
    for family, entries in groups.items():
        for detail in entries:
            for area in detail["area"].split(", "):
                by_area[family, area].append(detail)
    for row, (name, family, phase, level, note) in products.items():
        cells = values[row - 1]
        require(len(cells) <= len(headers), f"unexpected columns in row {row}")
        cells = cells + [None] * (len(headers) - len(cells))
        require(cells[0] == name, f"row {row} no longer matches {name}")
        for col, area in enumerate(headers[1:-1], 1):
            state = cells[col]
            require(state in (None, "", "N/A", "Testing", "Not Working", "Implemented"), f"bad cell {row}/{col}")
            key = f"{slug(name)}.{slug(area)}"
            excluded = state == "N/A" or area in SKIP
            done = state == "Implemented"
            features = by_area[family, area]
            missing = list(dict.fromkeys(x["gap"] for x in features if x["gap"].lower() not in EMPTY))
            simulated = [f"{x['feature']} ({x['demo']})" for x in features if x["demo"].lower() not in EMPTY]
            stream = "lighting" if area in ("RGB lighting", "Display") else GROUPS.get(family, "remaining")
            title = f"{name} / {area}"
            status = "excluded" if excluded else "done" if done else "open"
            requires = []
            if status == "open" and area != "Detected" and level == "Identify" and cells[headers.index("Detected")] != "N/A":
                requires.append(slug(name) + ".detected")
            risk = state == "Not Working"
            review = f"Review {area} evidence for {name}. Record the supported range and the next unresolved check."
            if status == "open" and area == "Overview page" and cells[headers.index("Sensor readings")] in (None, ""):
                requires.append(slug(name) + ".sensor-readings")
            if status == "open" and area == "Backup and restore" and cells[headers.index("Save to device")] in (None, ""):
                requires.append(slug(name) + ".save-to-device")
            tasks.append(task(key, title, stream, [f"tools/streams/submissions/{key}.json"], kind="feature", resource="desk", product=name, area=area,
                              family=family, phase=phase, level=level, notes=cells[-1],
                              source=f"{chr(65 + col)}{row}", details=features,
                              knowledge=f"{family}.md / {area}. {note}", implementation=state or "unbuilt",
                              missing=(missing or [f"Verify {title} against the product requirements."]) if status == "open" else [],
                              simulation="Family demo records — " + ", ".join(simulated) if simulated else "unknown",
                              hardware="verified" if done and not excluded else "unknown", status=status, requires=requires,
                              value=100 if risk else 80 if state == "Testing" else 55 if area == "Detected" else 40,
                              blockers=["diagnosis"] if risk else [],
                              next_action=review if status == "open" else "None",
                              acceptance=[f"Exercise {title} on the selected model.", *checks]))
    records = index(tasks)
    for key, edit in overrides.items():
        require(key in records, f"unknown override {key}")
        item = records[key]
        require(item["status"] != "excluded" and not set(edit) & {"id", "source", "area", "product", "kind"},
                f"cannot override {key}")
        require(edit.get("reason"), f"missing review reason for {key}")
        require(set(edit) <= {"reason", "resource", "requires", "value", "paths", "blockers", "stream", "missing",
                               "acceptance", "status", "next_action", "hardware", "simulation", "implementation"},
                f"unknown fields for {key}")
        if item["kind"] == "feature":
            require(not set(edit) & {"hardware", "status", "implementation"}, "the sheet owns feature status")
        if "paths" in edit and "resource" not in edit:
            item["resource"] = "build"
        item.update(edit)
    index(tasks)
    return {"products": len(products), "families": groups, "tasks": tasks}


def main():
    parser = argparse.ArgumentParser(description="Join the feature matrix, product tracker and family evidence.")
    for name in ("sheet", "tracker", "families", "overrides", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    sheet = json.loads(args.sheet.read_text())
    result = graph(sheet["values"], args.tracker.read_text(), args.families, json.loads(args.overrides.read_text()))
    result["source"] = {key: sheet.get(key) for key in ("range", "modified_time")}
    save(args.output, result)
    print(f"{result['products']} products, {len(result['families'])} families, {len(result['tasks'])} tasks")


if __name__ == "__main__":
    main()
