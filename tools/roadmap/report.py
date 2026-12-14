import json
import os
import re
import tempfile
from datetime import datetime, timedelta, timezone
from html import escape
from pathlib import Path


STYLE = """
:root {color-scheme:light dark;--ink:#112a38;--soft:#50616b;--line:#d4dfe3;--bg:#f1f5f7;--paper:white;
       --teal:#037765;--blue:#3862bd;--tag:#dcf4ef}
@media(prefers-color-scheme:dark){
:root {--ink:#e2eff4;--soft:#afbfcb;--line:#344858;--bg:#0b1923;--paper:#142733;
       --teal:#62dec9;--blue:#95baff;--tag:#133f41}}
* {box-sizing:border-box}
body {margin:auto;padding:clamp(14px,4vw,54px);max-width:1200px;font:15px/1.5 system-ui;color:var(--ink);
      font-variant-numeric:tabular-nums;background:var(--bg);overflow-wrap:anywhere}
header,.metrics,.columns,footer {display:flex;gap:14px;flex-wrap:wrap}
header,footer {justify-content:space-between;align-items:center}
h1 {font-size:clamp(26px,4vw,38px);letter-spacing:-.04em;margin:3px 0}
h2 {font-size:18px;margin:0 0 10px;letter-spacing:-.02em}
strong {display:block;font-size:34px;letter-spacing:-.03em}
span,small,footer {color:var(--soft);font-size:14px}
b {font-size:12px;letter-spacing:.12em;text-transform:uppercase;color:var(--teal)}
em {background:var(--tag);color:var(--teal);border-radius:24px;padding:5px 12px;font-style:normal;font-weight:600}
section,article {background:var(--paper);border:1px solid var(--line);border-radius:14px;padding:20px;min-width:0}
article {flex:1 1 160px}
section {flex:1 1 400px}
.metrics,.columns,footer {margin-top:16px}
ul {list-style:none;padding:0;margin:0}
li {padding:8px 0;border-top:1px solid var(--line)}
.chart {display:grid;grid-template-columns:auto 1fr auto;align-items:center;gap:8px;font-size:13px}
i {display:block;height:7px;border-radius:0 6px 6px 0;background:var(--teal);margin:2px 0}
i+i {background:var(--blue)}
.chart span:first-child {color:var(--teal);font-weight:600}
.chart span+span {color:var(--blue);font-weight:600}
"""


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


def count(data, key):
    value = data.get(key)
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
    problems = [f"{name} {step['status']}" for name, step in row.get("steps", {}).items() if step["status"] != "passed"]
    fields = (path.stem, row.get("status", "Unknown"), duration(row.get("seconds")),
              (row.get("head") or "")[:12], row.get("reason"), *problems)
    return " · ".join(str(value) for value in fields if value)


def render(root: Path, state: dict, now: datetime):
    now = now if now.tzinfo else now.replace(tzinfo=timezone.utc)
    folder = root / "campaign"
    date = now.date()
    stamp = now.isoformat(timespec="minutes")
    stats = read(root / "progress.json")
    tasks = {t["id"]: t for t in read(root / "backlog.json").get("tasks", [])}
    queue = read(root / "backlog.queue.json")
    rows = history(root / "history.jsonl", now)
    yesterday = next((r for at, r in reversed(rows) if at.date() == date - timedelta(days=1)), {})
    cards = [("Passing workflows", "completed_workflows"), ("Hardware cells", "hardware_verified"),
             ("Reviewed settings", "protocol_settings"), ("Hardware blockers", "hardware_only_blockers")]
    mode = f"{state['status'].capitalize()} · {state['mode']}"
    html = ['<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">',
            """<meta http-equiv="Content-Security-Policy" content="default-src 'none';style-src 'unsafe-inline'">""",
            f"<title>Coldplate roadmap · {date}</title><style>{STYLE}</style><body>",
            f"<header><div><b>Coldplate / Private</b><h1>Roadmap progress</h1><span>{stamp}</span></div>",
            f'<em>{escape(mode)}</em></header><div class="metrics">']
    md = [f"# Coldplate roadmap · {date}", "", f"{markdown(mode)} · {stamp}", "", "## Outcomes", ""]
    for name, key in cards:
        number = shown(count(stats, key))
        html.append(f"<article><span>{name}</span><strong>{escape(number)}</strong></article>")
        md.append(f"- {name} · {markdown(number)}")
    html.append('</div><div class="columns"><section><h2>Recorded coverage</h2>' + chart(rows) + "</section>")

    def section(heading, lines):
        html.extend([f"<section><h2>{heading}</h2><ul>", *(f"<li>{escape(s)}</li>" for s in lines), "</ul></section>"])
        md.extend(["", f"## {heading}", "", *(f"- {markdown(s)}" for s in lines)])

    queue_lines = []
    for key, name in (("ready", "Ready"), ("claims", "Assigned"), ("blocked", "Blocked")):
        value, baseline = count(queue, key), yesterday.get("queue", {}).get(key)
        delta = f" ({value - baseline:+d} since yesterday)" if None not in (value, baseline) else ""
        queue_lines.append(f"{name} · {shown(value)}{delta}")
    queue_lines.append(f"Build slots · {shown(queue.get('capacity'))}   /   Desk slots · {shown(queue.get('desk_capacity'))}")
    section("Queue", queue_lines)
    html.append('</div><div class="columns">')
    section("What changed", changes(stats, yesterday.get("outcomes"), tasks))
    jobs = []
    for key, job in sorted(state.get("jobs", {}).items(), key=lambda x: x[1].get("updated", 0), reverse=True):
        if job["phase"] in ("merged", "observed") and job.get("updated"):
            if datetime.fromtimestamp(job["updated"], now.tzinfo).date() < date:
                continue
        ref = f"PR #{job['pr']}" if job.get("pr") else job.get("branch")
        jobs.append(" · ".join(str(v) for v in (job["phase"], tasks.get(key, {}).get("title", key),
                                               job.get("owner"), ref, job.get("note")) if v))
    section("Campaign work", jobs or ["No open jobs or completions today."])
    html.append('</div><div class="columns">')

    def action(key):
        task = tasks.get(key, {})
        return " · ".join(x for x in (task.get("title", key), task.get("next_action")) if x)

    blockers = stats.get("hardware_only_blockers")
    section("Needs hardware", [action(k) for k in blockers or []]
            or ["No hardware-only blockers recorded." if blockers is not None else "Unknown"])
    suggestions = [f"Ready again · {action(k)}" for k in queue.get("newly_unblocked", [])]
    suggestions.extend(action(k) for k in queue.get("selected", []) if k not in queue.get("newly_unblocked", []))
    section("Queue suggestions", suggestions or ["No independent tasks selected at the last refresh."])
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
    note = ("Workflows include passes on earlier revisions. Only Implemented cells count as hardware verification. "
            "Elapsed timers can overlap. Unknown means there is no measurement.")
    html.append(f"</div><footer>{note}</footer></body></html>")
    md.extend(["", note, ""])
    write(folder / "daily" / f"{date}.md", "\n".join(md))
    write(folder / "index.html", "\n".join(html))
