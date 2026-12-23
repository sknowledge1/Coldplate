import base64
import hashlib
import json
import re
import tempfile
import unittest
from datetime import datetime, timezone
from pathlib import Path

import dashboard
import report
from allocation import scope, work
from test_campaign import sample


class Dashboard(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.folder = self.root / "campaign"
        self.folder.mkdir()
        self.now = datetime(2026, 1, 7, tzinfo=timezone.utc)
        self.state = dict(mode="autonomous", status="running", jobs={}, events=[], lease=None, epoch=1)
        self.tasks = work.index([sample(f"task-{n}", title=f"Task {n}", benefit=f"Benefit {n}") for n in range(10)])
        self.queue = work.schedule(self.tasks, {}, 1)

    def save(self, name, data):
        path = self.root / name
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_text(json.dumps(data))

    def render(self):
        self.save("backlog.json", {"tasks": list(self.tasks.values())})
        self.save("backlog.queue.json", self.queue)
        self.save("campaign/scope.json", scope(self.tasks))
        report.render(self.root, self.state, self.now)
        return (self.folder / "index.html").read_text()

    def test_five_across_midnight_omit_blocks_and_include_prior_attempts(self):
        for n in range(8):
            self.state["jobs"][f"task-{n}"] = dict(phase="observed", updated=self.now.timestamp() - n - 1)
        self.state["jobs"]["task-2"].update(phase="blocked")
        self.state["jobs"]["task-0"].update(phase="merged", pr=42)
        self.state["archive"] = [dict(task="task-8", phase="observed", updated=self.now.timestamp() - 2.5)]
        html = self.render().split('class="completed">')[1].split("</section>")[0]
        self.assertEqual(re.findall(r"<h3>Task (\d+)</h3>", html), ["0", "1", "8", "3", "4"])
        self.assertIn("Merged · PR #42", html)
        self.assertEqual(html.count("Research complete"), 4)
        self.assertIn("06 Jan", html)
        self.assertIn("Benefit 8", html)

    def test_scope_priority_capacity_and_slots_match_dispatch(self):
        self.tasks["task-9"]["resource"] = "build"
        entries = scope(self.tasks)
        entries["task-9"]["first"] = True
        del entries["task-0"]
        self.state["jobs"]["task-1"] = dict(phase="observed")
        self.tasks["task-2"]["blockers"] = ["device"]
        for slots in (0, 1):
            self.queue["capacity"] = slots
            plan = dashboard.forecast(self.tasks, self.queue, entries, self.state)
            self.assertEqual(plan.available, ["task-9", "task-3"] if slots else ["task-3", "task-4"])
            self.assertNotIn("task-2", plan.preview())
        self.assertEqual(dashboard.forecast(self.tasks, self.queue, {}, self.state).eligible, [])

    def test_build_capacity_and_campaign_holds(self):
        self.tasks = work.index([sample("restore", resource="build")])
        self.queue = work.schedule(self.tasks, {}, 0)
        html = self.render()
        self.assertIn("Later", html)
        for report_text in (html, (self.folder / "daily/2026-01-07.md").read_text()):
            self.assertIn("Eligible for assignment · 1", report_text)
            self.assertIn("Fits available slots and paths · 0", report_text)
            self.assertIn("Waiting for capacity or shared files.", report_text)
        self.queue["capacity"] = 1
        self.assertIn("Fits available slots and paths · 1", self.render())
        self.state["status"] = "paused"
        self.assertNotIn("restore", self.render())
        self.state["status"] = "running"
        (self.folder / "STOP").touch()
        self.assertNotIn("restore", self.render())
        self.assertNotIn("restore", (self.folder / "daily/2026-01-07.md").read_text())

    def test_now_waiting_expiry_stop_and_hostile_input(self):
        self.state["jobs"]["task-1"] = dict(phase="assigned", resource="desk", activity="<img src=x>")
        self.assertIn("Saved for later", self.render())
        self.state["lease"] = dict(token="private-token", until=self.now.timestamp() + 300)
        page = self.render()
        self.assertIn("&lt;img src=x&gt;", page)
        self.assertIn("Benefit 1", page)
        self.assertNotIn("private-token", page)
        self.assertNotIn("<img", page)
        _, script = page.split("<script>")
        code, _ = script.split("</script>")
        self.assertIn("sha256-" + base64.b64encode(hashlib.sha256(code.encode()).digest()).decode(), page)
        self.state["lease"]["until"] = self.now.timestamp() - 1
        self.assertIn("Waiting for recovery", self.render())
        (self.folder / "STOP").touch()
        self.assertIn("Campaign stopped", self.render())

    def test_a_live_worker_shows_as_working_between_cycles(self):
        for n in (1, 2):
            self.state["jobs"][f"task-{n}"] = dict(phase="working", owner=f"worker-{n}", activity=f"Step {n}")
        until = int(self.now.timestamp()) + 300
        self.state["workers"] = {"worker-1": dict(token="private-token", until=until)}
        for lease in (None, dict(token="lost", until=until - 400)):
            self.state["lease"] = lease
            page = self.render()
            self.assertIn("Step 1", page)
            self.assertNotIn("Step 2", page)
            self.assertIn(f'data-until="{until}"', page)
            self.assertIn("Saved for later", page)
            self.assertNotIn("private-token", page)

    def test_overnight_handoff_and_automatic_refresh(self):
        self.save("campaign/handoff.json", dict(status="waiting", title="Next owner request", benefit="Safer saves",
                                                after="PR #10"))
        self.save("campaign/nightly/2026-01-07.json", {"status": "running", "epoch": 1, "steps": {"visual": {"status": "running"}}})
        html = self.render()
        self.assertIn("Priority after PR #10", html)
        self.assertIn("Comparing light and dark screens", html)
        self.save("campaign/state.json", dict(self.state, status="paused"))
        report.refresh(self.root)
        self.assertIn("Campaign paused", (self.folder / "index.html").read_text())

    def test_a_bundle_is_one_assignment_with_each_title(self):
        self.now = datetime(2026, 1, 7, 12, tzinfo=timezone.utc)
        self.state["lease"] = dict(token="token", until=self.now.timestamp() + 300)
        for group, phase in ((["task-1", "task-2", "task-3"], "working"), (["task-4", "task-5"], "merged")):
            for key in group:
                self.state["jobs"][key] = dict(phase=phase, owner="worker-" + group[0], branch="roadmap/" + group[0],
                                               bundle=group, pr=9 if phase == "merged" else None,
                                               updated=self.now.timestamp() - 60)
        html = self.render()
        working = html.split('class="current">')[1].split('class="stale"')[0]
        self.assertEqual(working.count('class="active"'), 1)
        self.assertEqual(re.findall(r"Task \d", working), ["Task 1", "Task 2", "Task 3"])
        done = html.split('class="completed">')[1].split("</section>")[0]
        self.assertEqual(done.count("PR #9"), 1)
        self.assertEqual(re.findall(r"Task \d", done), ["Task 4", "Task 5"])
        daily = (self.folder / "daily/2026-01-07.md").read_text()
        self.assertIn("- working · Task 1 + Task 2 + Task 3 · worker-task-1", daily)
        self.assertIn("- merged · Task 4 + Task 5 · worker-task-4 · PR \\#9", daily)


    def test_up_next_shows_a_bundle_once(self):
        for n in (1, 2, 3):
            self.tasks[f"task-{n}"].update(resource="build", paths=["demo.rs"])
        self.queue["capacity"] = 1
        html = self.render().split('class="next">')[1].split("</section>")[0]
        self.assertEqual(re.findall(r"<h3>(Task \d)</h3>", html), ["Task 0", "Task 1", "Task 4"])
        self.assertEqual(re.findall(r"<li>(Task \d)</li>", html), ["Task 2", "Task 3"])

if __name__ == "__main__":
    unittest.main()
