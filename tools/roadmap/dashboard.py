import base64
import hashlib
import json
from dataclasses import dataclass, field
from datetime import datetime
from html import escape
from pathlib import Path

import storage
from allocation import FINISHED, bundles, ranked
from outcomes import describe


STYLE = Path(__file__).with_suffix(".css").read_text(encoding="utf-8")
SCRIPT = """
const live = document.querySelector('[data-until]');
function update() {
    if (live && Date.now() >= Number(live.dataset.until) * 1000) {
        document.body.classList.add('expired');
    }
}
update();
setInterval(update, 1000);
setInterval(() => {
    if (!document.hidden && !document.querySelector('details[open]') && !String(getSelection())) location.reload();
}, 30000);
"""
DIGEST = base64.b64encode(hashlib.sha256(SCRIPT.encode()).digest()).decode()
SYMBOL = """<svg class="mark" viewBox="0 0 40 40" fill="none" aria-hidden="true">
<rect width="40" height="40" rx="12" fill="currentColor"/>
<g fill="var(--card)"><circle cx="20" cy="20" r="3"/>""" + "".join(
    f'<path transform="rotate({angle} 20 20)" d="M17 15C12 8 22 4 27 9C25 10 23 12 22 15Q20 14 17 15Z"/>'
    for angle in range(0, 360, 90)) + "</g></svg>"
STAGES = {"assigned": "Assigned", "working": "In development", "published": "Checks and review",
          "reviewed": "Reviewed", "observed": "Research complete", "merged": "Merged"}
NIGHT = {"workflows": "Testing simulated cooling systems", "visual": "Comparing light and dark screens",
         "fuzz": "Testing unexpected inputs"}


def stamp(timestamp, now):
    if not timestamp:
        return "Time unavailable"
    when = datetime.fromtimestamp(timestamp, now.tzinfo)
    return when.strftime("%H:%M" if when.date() == now.date() else "%d %b · %H:%M")


def recent(state):
    jobs = [*state.get("archive", []), *(dict(job, task=key) for key, job in state.get("jobs", {}).items())]
    order = {(e.get("task"), e["at"]): i for i, e in enumerate(state.get("events", []))
             if e["event"] in ("merged", "observe")}
    finished = [job for job in jobs if job["phase"] in ("merged", "observed")]
    seen, result = set(), []
    for job in sorted(finished, key=lambda j: (j.get("updated", 0), order.get((j["task"], j.get("updated")), -1)),
                      reverse=True):
        if job["task"] not in seen:
            seen.update(job.get("bundle", [job["task"]]))
            result.append(job)
    return result[:5]


def others(job, key, tasks):
    titles = [describe(tasks.get(k, {"title": k}))[0] for k in job.get("bundle", [key]) if k != key]
    return f'<ul class="members">{"".join(f"<li>{escape(t)}</li>" for t in titles)}</ul>' if titles else ""


@dataclass
class Forecast:
    eligible: list[str] | None
    available: list[str] | None
    message: str = ""
    groups: list[list[str]] = field(default_factory=list)

    def preview(self):
        if not self.eligible or self.available is None:
            return []
        later = {k for group in self.groups for k in group[1:]}
        return [k for k in dict.fromkeys(self.available + self.eligible) if k not in later][:3]


def forecast(tasks, queue, scope, state):
    if scope is None or "ready" not in queue or "claims" not in queue or tasks is None:
        return Forecast(None, None, "Assignment snapshot unavailable.")
    eligible = ranked(tasks, queue, scope, state)
    if state["status"] != "running":
        return Forecast(eligible, None, f"Campaign {state['status']}. No new work can start.")
    if not eligible:
        return Forecast([], [], "No eligible task in the current mode.")
    if queue.get("capacity") is None:
        return Forecast(eligible, None, "Build capacity unknown.")
    groups = bundles(tasks, queue, scope, state, queue["capacity"])
    available = [k for group in groups for k in group]
    return Forecast(eligible, available, "" if available else "Waiting for capacity or shared files.", groups)


def label(job, task):
    if job.get("title") and job["title"] != task.get("title"):
        task = {"title": job["title"], "kind": "plan"}
    return describe(task)


def stage(job):
    text = STAGES[job["phase"]]
    if job.get("pr"):
        text += f" · PR #{job['pr']}"
    return escape(text)


def panel(headline, message, detail="", members=""):
    return (f'<div class="focus"><h3>{escape(headline)}</h3><p>{escape(message)}</p>{members}'
            + (f'<div class="step">{escape(detail)}</div>' if detail else "") + "</div>")


def current(state, tasks, now, overnight):
    lease = state.get("lease") or {}
    workers = storage.live(state, now.timestamp())
    status = state["status"]
    if status != "running":
        return panel(f"Campaign {status}", "No new work can start. Unfinished work is saved.")
    if (overnight.get("status") == "running" and overnight.get("epoch") == state.get("epoch")
            and lease.get("until", 0) <= now.timestamp() and not workers):
        steps = overnight.get("steps", {})
        active = next((NIGHT.get(k, k) for k, v in steps.items() if v["status"] == "running"), "Preparing tests")
        return panel("Overnight verification", "Catch regressions before they reach your cooling system.", active)
    active = [(key, job) for key, job in state["jobs"].items() if job["phase"] not in FINISHED]
    cycle = lease.get("until", 0) > now.timestamp()
    if not cycle and lease and not workers:
        return panel("Waiting for recovery", "The last activity check expired. Saved work will be checked before it resumes.")
    if not active:
        if cycle:
            return panel("Choosing the next task", "Checking priorities, available resources and dependencies.")
        return panel("Between tasks", "No task is in progress. Check scheduled runs separately in T3.")
    result = []
    seen = set()
    for key, job in active:
        if key in seen:
            continue
        seen.update(job.get("bundle", [key]))
        task = tasks.get(key, {"title": key})
        title, benefit = label(job, task)
        live = cycle or job.get("owner") in workers
        badge = stage(job) if live else "Saved for later"
        if live and job.get("activity") and job["phase"] == "assigned":
            badge = "Research" if job.get("resource") == "desk" else "In progress"
        time = stamp(job.get("updated"), now)
        if not live and job.get("pr"):
            badge = f'Waiting · PR #{escape(str(job["pr"]))}'
        detail = job.get("activity") if live else ""
        if not detail:
            detail = job.get("note") or task.get("next_action")
        result.append(f'<div class="active"><div class="meta">{badge}<time>{time}</time></div>'
                      + panel(title, benefit, detail, others(job, key, tasks)) + "</div>")
    return "".join(result)


def upcoming(tasks, plan, scope, handoff, waiting):
    items = []
    if waiting:
        items.append(("Overnight verification", "Check device workflows and both themes in isolation.", "Queued", ""))
    if handoff.get("status") == "waiting":
        items.append((handoff["title"], handoff["benefit"], "Priority after " + handoff["after"], ""))
    for key in plan.preview():
        badge = "Fits" if key in plan.available else "Later"
        if scope[key].get("first") is True:
            badge = "Priority · " + badge
        group = next((g for g in plan.groups if g[0] == key), [key])
        items.append((*describe(tasks[key]), badge, others({"bundle": group}, key, tasks)))
    if not items:
        return f"<li>{escape(plan.message)}</li>"
    return "".join(f'<li><span class="rank">{index:02d}</span><div><div class="meta">{escape(tag)}</div>'
                   f'<h3>{escape(title)}</h3><p>{escape(benefit)}</p>{members}</div></li>'
                   for index, (title, benefit, tag, members) in enumerate(items[:3], 1))


def completions(tasks, state, now):
    result = []
    for job in recent(state):
        task = tasks.get(job["task"], {"title": job["task"]})
        title, benefit = label(job, task)
        time = stamp(job.get("updated"), now)
        result.append(f'<li><span class="tick" aria-hidden="true">✓</span><div><h3>{escape(title)}</h3>'
                      f'<p>{escape(benefit)}</p>{others(job, job["task"], tasks)}</div>'
                      f'<div class="result"><span>{stage(job)}</span>'
                      f'<time>{time}</time></div></li>')
    return "".join(result) or "<li>Verified results will appear here.</li>"


def overview(folder, tasks, plan, scope, state, now, mode):
    def data(name):
        path = folder / name
        return json.loads(path.read_text()) if path.exists() else {}

    day = now.date().isoformat()
    overnight = data(f"nightly/{day}.json")
    request = data("nightly/request.json")
    waiting = (not overnight and request.get("day") == day and request.get("epoch") == state.get("epoch")
               and state["status"] == "running" and request.get("status") == "queued")
    leases = [state.get("lease") or {}, *storage.live(state, now.timestamp()).values()]
    until = max(lease.get("until", 0) for lease in leases)
    live = f' data-until="{int(until)}"' if until > now.timestamp() else ""
    stamp = now.strftime("%d %b %Y · %H:%M:%S %Z")
    total = len({tuple(job.get("bundle", [key])) for key, job in state["jobs"].items() if job["phase"] not in FINISHED})
    layout = "layout" if total > 1 and live and state["status"] == "running" else "layout compact"
    return f"""<header><div class="brand">{SYMBOL}Coldplate</div><span class="mode">{escape(mode)}</span></header>
    <div class="title"><h1>Roadmap progress</h1><small>Updated {stamp}</small></div>
    <div class="{layout}"><section class="now"{live}><h2>Working now</h2>
    <div class="current">{current(state, tasks, now, overnight)}</div>
    <div class="stale">Activity check overdue. Waiting for a fresh update.</div></section>
    <section class="next"><h2>Up next</h2><ol>{upcoming(tasks, plan, scope, data("handoff.json"), waiting)}</ol>
    </section></div>
    <section class="completed"><h2>Last five completed tasks</h2><ul>{completions(tasks, state, now)}</ul></section>"""
