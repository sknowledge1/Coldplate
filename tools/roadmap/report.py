import json
import os
import re
import sys
import tempfile
import time
from datetime import datetime, timedelta, timezone
from html import escape
from pathlib import Path

from allocation import LIMITS, POLICY
from dashboard import DIGEST, SCRIPT, STYLE, forecast, overview
from storage import Store


def refresh(root):
    try:
        with Store(root).locked() as store:
            render(root, store.state, datetime.fromtimestamp(time.time(), timezone.utc))
    except Exception as error:
        print(f"dashboard refresh failed: {error}", file=sys.stderr)


def read(path):
    return json.loads(path.read_text(encoding="utf-8")) if path.exists() else {}


def write(path, contents):
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    out = tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=path.parent, delete=False)
    try:
        with out:
            out.write(contents)
        os.replace(out.name, path)
    finally:
        Path(out.name).unlink(missing_ok=True)


def history(path, now):
    rows = {}
    if path.exists():
        with path.open(encoding="utf-8") as stream:
            for line in stream:
                if not line.strip():
                    continue
                try:
                    row = json.loads(line)
                except json.JSONDecodeError:
                    if line.endswith("\n"):
                        raise
                    break
                when = datetime.fromisoformat(row["at"]).astimezone(now.tzinfo)
                if now - timedelta(days=15) <= when <= now:
                    rows[when] = row
    return sorted(rows.items())


def count(value):
    return len(value) if isinstance(value, (list, dict)) else value


def shown(value):
    return "Unknown" if value is None else str(value)


def duration(seconds):
    if seconds is None:
        return "Unknown"
    if seconds < 60:
        return f"{seconds:g} s"
    if seconds < 3600:
        return f"{seconds / 60:.1f} min"
    return f"{seconds / 3600:.1f} h"


def chart(rows):
    points = [(at, stats["completed_workflows"], len(stats["hardware_verified"]))
              for at, row in rows if (stats := row["outcomes"]).get("completed_workflows") is not None
              and stats.get("hardware_verified") is not None]
    days = {at.date(): (at, workflows, cells) for at, workflows, cells in points}
    daily = len(days) > 1
    points = list(days.values())[-14:] if daily else points[-8:]
    if not points:
        return "<small>No paired measurements yet.</small>"
    scale = max([1] + [max(w, c) for _, w, c in points])
    result = '<div class="chart"><small>Day</small>' if daily else '<div class="chart"><small>Time</small>'
    result += '<div><span>Workflows</span> · <span>Hardware cells</span></div><small>Counts</small>'
    for at, workflows, cells in points:
        stamp = at.strftime("%d %b" if daily else "%H:%M")
        bars = "".join(f'<i style="width:{n * 100 / scale:.2f}%"></i>' for n in (workflows, cells))
        result += f"<span>{escape(stamp)}</span><div>{bars}</div><div>{int(workflows)} / {cells}</div>"
    return result + "</div>"


def changes(stats, previous, tasks):
    if previous is None:
        return ["No snapshot from the previous day. Today’s measurements form the baseline."]
    lines = []
    for key, label in (("passing_revisions", "Passing workflows"), ("hardware_verified", "Hardware cells"),
                       ("protocol_settings", "Reviewed settings"), ("hardware_only_blockers", "Hardware blockers")):
        if previous.get(key) is None or stats.get(key) is None:
            lines.append(f"{label} · Comparison unavailable")
            continue
        before, after = set(previous[key]), set(stats[key])
        for verb, keys in (("added", after - before), ("removed", before - after)):
            if keys:
                lines.append(f"{label} {verb} · " + ", ".join(tasks.get(k, {}).get("title", k) for k in sorted(keys)))
    return lines or ["No change in recorded coverage or hardware blockers since yesterday."]


def markdown(text):
    return re.sub(r"([\\\x60*_\[\]#|~])", r"\\\1", escape(" ".join(text.split()), quote=False))


def nightly(folder, date):
    path = max((p for p in folder.glob("????-??-??.json") if p.stem <= str(date)), default=None)
    if not path:
        return "No overnight run recorded."
    row = read(path)
    problems = [f"{name} {step['status']}" + (f" ({step['reason']})" if step.get("reason") else "")
                for name, step in row.get("steps", {}).items() if step["status"] != "passed"]
    fields = (path.stem, row.get("status", "Unknown"), duration(row.get("seconds")),
              (row.get("head") or "")[:12], row.get("reason"), *problems)
    return " · ".join(str(value) for value in fields if value)


def render(root: Path, state: dict, now: datetime):
    now = now if now.tzinfo else now.replace(tzinfo=timezone.utc)
    folder = root / "campaign"
    if (folder / "STOP").exists():
        state = dict(state, status="stopped")
    date = now.date()
    stamp = now.isoformat(timespec="minutes")
    stats = read(root / "progress.json")
    backlog = read(root / "backlog.json")
    tasks = {t["id"]: t for t in backlog.get("tasks", [])}
    queue = read(root / "backlog.queue.json")
    scope = read(folder / "scope.json") if (folder / "scope.json").exists() else None
    plan = forecast(tasks if "tasks" in backlog else None, queue, scope, state)
    rows = history(root / "history.jsonl", now)
    yesterday = next((r for at, r in reversed(rows) if at.date() == date - timedelta(days=1)), {})
    cards = [("Passing workflows", "completed_workflows"), ("Hardware cells", "hardware_verified"),
             ("Reviewed settings", "protocol_settings"), ("Hardware blockers", "hardware_only_blockers")]
    mode = f"Coordinator · {state['status'].capitalize()} · {state['mode']}"
    html = ['<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">',
            f"""<meta http-equiv="Content-Security-Policy" content="default-src 'none';style-src 'unsafe-inline';"""
            f"""script-src 'sha256-{DIGEST}'">""",
            f"<title>Coldplate roadmap · {date}</title><style>{STYLE}</style><body>",
            overview(folder, tasks, plan, scope, state, now, mode), '<div class="metrics">']
    md = [f"# Coldplate roadmap · {date}", "", f"{markdown(mode)} · {stamp}", "",
          "Check scheduled runs separately in T3.", "", "## Outcomes", ""]
    for name, key in cards:
        number = shown(count(stats.get(key)))
        caption = {"Hardware cells": "Verified on hardware", "Passing workflows": "Workflows passed"}.get(name, name)
        html.append(f"<article><span>{caption}</span><strong>{escape(number)}</strong></article>")
        md.append(f"- {name} · {markdown(number)}")
    html.append('</div><details><summary>Coverage, blockers and activity</summary>'
                '<div class="columns"><section><h2>Recorded coverage</h2>' + chart(rows) + "</section>")

    def section(heading, lines):
        html.extend([f"<section><h2>{heading}</h2><ul>", *(f"<li>{escape(s)}</li>" for s in lines), "</ul></section>"])
        md.extend(["", f"## {heading}", "", *(f"- {markdown(s)}" for s in lines)])

    queue_lines = [f"Eligible for assignment · {shown(count(plan.eligible))}",
                   f"Fits available slots and paths · {shown(count(plan.available))}"]
    for key, name in (("claims", "Assigned"), ("blocked", "Waiting on dependencies or blockers"),
                      ("ready", "Graph rows with no unmet prerequisites")):
        value, baseline = count(queue.get(key)), count(yesterday.get("queue", {}).get(key))
        delta = f" ({value - baseline:+d} since yesterday)" if None not in (value, baseline) else ""
        queue_lines.append(f"{name} · {shown(value)}{delta}")
    limits = LIMITS | POLICY["modes"][state["mode"]]
    slots = queue.get("capacity")
    builds = min(slots, limits["builds"]) if slots is not None else None
    queue_lines.append(f"Campaign worker limit · {limits['workers']}")
    queue_lines.append(f"Build slots · {shown(builds)}")
    queue_lines.append("Last recorded capacity. Dispatch checks live limits.")
    section("Queue", queue_lines)
    html.append('</div><div class="columns">')
    section("What changed", changes(stats, yesterday.get("outcomes"), tasks))
    jobs = []
    historical = []
    seen = set()
    for key, job in sorted(state.get("jobs", {}).items(), key=lambda x: x[1].get("updated", 0), reverse=True):
        if job["phase"] in ("merged", "observed") and job.get("updated"):
            if datetime.fromtimestamp(job["updated"], now.tzinfo).date() < date:
                continue
        if key in seen:
            continue
        group = job.get("bundle", [key])
        seen.update(group)
        title = " + ".join(tasks.get(k, {}).get("title", k) for k in [key, *(k for k in group if k != key)])
        if job["phase"] == "blocked" and all(tasks.get(k, {}).get("status") == "done" for k in group):
            historical.append(title)
            continue
        ref = f"PR #{job['pr']}" if job.get("pr") else job.get("branch")
        jobs.append(" · ".join(str(v) for v in (job["phase"], title, job.get("owner"), ref, job.get("note")) if v))
    section("Campaign work", jobs or ["No open jobs or completions today."])
    if historical:
        section("Earlier blocks resolved in the tracker", historical)
    html.append('</div><div class="columns">')

    def action(key):
        task = tasks.get(key, {})
        return " · ".join(x for x in (task.get("title", key), task.get("next_action")) if x)

    blockers = stats.get("hardware_only_blockers")
    section("Needs hardware", [action(k) for k in blockers or []]
            or ["No hardware-only blockers recorded." if blockers is not None else "Unknown"])
    section("Queue suggestions", [action(k) for k in plan.available or []] or [plan.message])
    html.append('</div><div class="columns">')
    events = []
    for event in state.get("events", []):
        when = datetime.fromtimestamp(event["at"], now.tzinfo)
        if when.date() == date and when <= now:
            events.append(" · ".join(str(v) for v in (when.strftime("%H:%M"), event["event"],
                                                      event.get("task"), event.get("detail")) if v))
    section("Today’s activity", events[::-1] or ["No activity logged today."])
    timing = [f"Overnight · {nightly(folder / 'nightly', date)}"]
    timing.extend(f"{label} · {duration(stats.get(key))}" for key, label in (
        ("median_device_seconds", "Median device lead time"), ("cargo_wait_seconds", "Cargo queue"),
        ("cargo_execution_seconds", "Cargo commands")))
    timing.extend(f"Recorded {key} delay · {duration(stats.get('recorded_loss_seconds', {}).get(key))}"
                  for key in ("build", "integration", "duplication"))
    section("Verification and timing", timing)
    note = ("Workflow counts include earlier versions. Hardware counts cover verified features. "
            "Elapsed timers can overlap. Unknown means there is no measurement.")
    html.append(f"</div><p>{note}</p></details><footer>Updates every 30 seconds. Refresh pauses while details are open. "
                f"Research records findings. Merged changes have reached the main branch.</footer>"
                f"<script>{SCRIPT}</script></body></html>")
    md.extend(["", note, ""])
    cleanup = folder / "nightly" / str(date) / "cleanup.md"
    if cleanup.is_file() and not cleanup.is_symlink():
        try:
            md.append(cleanup.read_text(encoding="utf-8"))
        except (OSError, UnicodeError):
            md.append(f"Could not read the cleanup report for {date}.\n")
    write(folder / "daily" / f"{date}.md", "\n".join(md))
    write(folder / "index.html", "\n".join(html))
