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
        entries["task-0"]["identity"] = "outdated"
        self.state["jobs"]["task-1"] = dict(phase="observed")
        self.tasks["task-2"]["blockers"] = ["device"]
        for slots in (0, 1):
            self.queue["capacity"] = slots
            rows = dashboard.forecast(self.tasks, self.queue, entries, self.state)
            self.assertEqual([key for key, ready in rows if ready],
                             ["task-9", "task-3"] if slots else ["task-3", "task-4"])
            self.assertNotIn("task-2", [k for k, ready in rows])
        self.assertEqual(dashboard.forecast(self.tasks, self.queue, {}, self.state), [])

    def test_now_waiting_expiry_stop_and_hostile_input(self):
        self.state["jobs"]["task-1"] = dict(phase="assigned", resource="desk", activity="<img src=x>")
        self.assertIn("Saved for later", self.render())
        self.state["lease"] = dict(token="private-token", until=self.now.timestamp() + 300)
        page = self.render()
        self.assertIn("&lt;img src=x&gt;", page)
        self.assertIn("Benefit 1", page)
        self.assertNotIn("private-token", page)
        self.assertNotIn("<img", page)
        code, = re.findall(r"<script>(.*?)</script>", page, re.DOTALL)
        self.assertIn("sha256-" + base64.b64encode(hashlib.sha256(code.encode()).digest()).decode(), page)
        self.state["lease"]["until"] = self.now.timestamp() - 1
        self.assertIn("Waiting for recovery", self.render())
        (self.folder / "STOP").touch()
        self.assertIn("Campaign stopped", self.render())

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


if __name__ == "__main__":
    unittest.main()
