import json
import tempfile
import unittest
from datetime import datetime
from pathlib import Path
from unittest.mock import patch

import report
from allocation import scope, work
from test_campaign import sample


class DailyReport(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.now = datetime.fromisoformat("2026-04-02T01:10:00+01:00")
        self.state = {"mode": "autonomous", "status": "paused", "jobs": {}, "events": []}
        self.home = self.root / "campaign"
        self.page = self.home / "index.html"
        self.daily = self.home / "daily/2026-04-02.md"

    def save(self, name, value):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(value))

    def test_first_day_and_replacement(self):
        report.render(self.root, self.state, self.now)
        self.assertIn("Hardware cells · Unknown", self.daily.read_text())
        self.assertIn("No snapshot from the previous day", self.daily.read_text())
        self.assertIn("No overnight run recorded", self.page.read_text())
        self.assertIn("Eligible for assignment · Unknown", self.daily.read_text())
        for path in (self.page, self.daily):
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        self.save("progress.json", {"hardware_verified": [], "recorded_loss_seconds": {"build": 0}})
        self.state.update(status="running")
        report.render(self.root, self.state, self.now)
        md = self.daily.read_text()
        self.assertIn("Hardware cells · 0", md)
        self.assertIn("Recorded build delay · 0 s", md)
        self.assertIn("Recorded duplication delay · Unknown", md)
        self.assertIn("Running · autonomous", self.page.read_text())
        self.assertNotIn("Paused", md)

    def test_refresh_includes_only_todays_cleanup_once(self):
        detail = self.home / "nightly/2026-04-02/cleanup.md"
        detail.parent.mkdir(parents=True)
        detail.write_text("## Coldplate cleanup for 2026-04-02\n\nBuild active.\n")
        for _ in range(2):
            report.render(self.root, self.state, self.now)
            self.assertEqual(self.daily.read_text().count(detail.read_text()), 1)
        detail.write_text("## Coldplate cleanup for 2026-04-02\n\nFiles kept.\n")
        report.render(self.root, self.state, self.now)
        self.assertNotIn("Build active.", self.daily.read_text())
        self.assertTrue(self.daily.read_text().endswith(detail.read_text()))
        report.render(self.root, self.state, self.now.replace(day=3))
        self.assertNotIn("Coldplate cleanup", (self.home / "daily/2026-04-03.md").read_text())
        detail.write_bytes(b"\xff")
        report.render(self.root, self.state, self.now)
        self.assertIn("Could not read the cleanup report", self.daily.read_text())
        detail.unlink()
        detail.symlink_to(self.page)
        report.render(self.root, self.state, self.now)
        self.assertNotIn("<!doctype", self.daily.read_text())

    def test_comparison_respects_midnight(self):
        def row(at, key):
            return {"at": at, "queue": {"ready": 3}, "outcomes": {
                "passing_revisions": {"pair": []}, "completed_workflows": 1,
                "hardware_verified": [key], "hardware_only_blockers": ["flow"], "protocol_settings": []}}

        prior = row("2026-04-01T22:55:00Z", "lost")
        recent = row("2026-04-01T23:35:00Z", "new")
        old = row("2026-04-01T22:00:00Z", "outdated")
        (self.root / "history.jsonl").write_text("".join(json.dumps(r) + "\n" for r in (recent, prior, old)) + '{"')
        self.save("progress.json", recent["outcomes"])
        self.save("backlog.json", {"tasks": [{"id": "flow", "title": "Flow", "next_action": "Try a sensor."}]})
        self.save("backlog.queue.json", {"newly_unblocked": ["fans"], "ready": ["fans"], "capacity": 0})
        self.save("campaign/nightly/2026-04-01.json", {"status": "passed"})
        self.save("campaign/nightly/2026-04-02.json", {
            "steps": {"visual": {"status": "skipped", "reason": "no proven build"}, "fuzz": {"status": "failed"}},
            "seconds": 70, "status": "failed", "reason": "Missing frames", "head": "12345678"})
        self.state.update(status="stopped", jobs={"flow": {"phase": "observed", "owner": "qa"},
                                                  "fans": {"phase": "merged", "pr": 12}})
        report.render(self.root, self.state, self.now)
        for phrase in ["Hardware cells added · new", "Hardware cells removed · lost", "Flow · Try a sensor.",
                       "Graph rows with no unmet prerequisites · 1 (-2 since yesterday)",
                       "Build slots · 0", "observed · Flow · qa",
                       "2026-04-02 · failed · 1.2 min · 12345678 · Missing frames"]:
            self.assertIn(phrase, self.daily.read_text())
        self.assertIn("visual skipped (no proven build) · fuzz failed", self.page.read_text())
        self.assertIn("merged · fans · PR #12", self.page.read_text())
        self.assertIn("width:100.00%", self.page.read_text())
        self.assertNotIn("outdated", self.daily.read_text())

    def test_completed_investigation_keeps_the_old_block_out_of_active_work(self):
        self.save("backlog.json", {"tasks": [{"id": "save", "title": "Demo save timing", "status": "done"}]})
        self.state.update(status="running", jobs={"save": {"phase": "blocked", "note": "Await decision"},
                                                  "meter": {"phase": "blocked", "note": "Measure output"}})
        report.render(self.root, self.state, self.now)
        for path in (self.page, self.daily):
            active, history = path.read_text().split("Earlier blocks resolved in the tracker")
            self.assertIn("Measure output", active)
            self.assertNotIn("Await decision", active)
            self.assertIn("Demo save timing", history)
            self.assertIn("Check scheduled runs separately", active)

    def test_suggestions_follow_campaign_assignments(self):
        tasks = work.index([sample(k) for k in ("observed", "blocked", "merged", "claimed", "next")])
        self.save("backlog.json", {"tasks": list(tasks.values())})
        self.save("campaign/scope.json", scope(tasks))
        claims = {"claimed": {"task": tasks["claimed"], "owner": "worker"}}
        queue = work.schedule(tasks, {"claims": claims, "blocked": {"observed": {}, "merged": {}}}, 1)
        self.save("backlog.queue.json", queue)
        self.state.update(status="running", jobs={key: {"phase": key} for key in ("observed", "blocked", "merged")})
        report.render(self.root, self.state, self.now)
        for path, end in ((self.daily, "\n## "), (self.page, "</section>")):
            text = path.read_text()
            self.assertIn("Graph rows with no unmet prerequisites · 4", text)
            self.assertIn("Eligible for assignment · 1", text)
            self.assertIn("Fits available slots and paths · 1", text)
            self.assertIn("Assigned · 1", text)
            suggestions = text.split("Queue suggestions")[1].split(end)[0]
            self.assertIn("next", suggestions)
            for key in ("observed", "merged", "blocked", "claimed"):
                self.assertNotIn(key, suggestions)

        self.state["jobs"]["next"] = {"phase": "observed"}
        report.render(self.root, self.state, self.now)
        for path in (self.daily, self.page):
            self.assertIn("Eligible for assignment · 0", path.read_text())
            self.assertIn("No eligible task in the current mode.", path.read_text())

    def test_full_speed_can_start_three_independent_desk_tasks(self):
        tasks = work.index([sample(k) for k in ("fans", "alarms", "pumps")])
        queue = work.schedule(tasks, {}, 1)
        self.assertEqual(len(queue["selected"]), 2)
        self.save("backlog.json", {"tasks": list(tasks.values())})
        self.save("backlog.queue.json", queue)
        self.save("campaign/scope.json", scope(tasks))
        self.state.update(status="running", mode="full-speed")
        report.render(self.root, self.state, self.now)
        for path, end in ((self.daily, "\n## "), (self.page, "</section>")):
            text = path.read_text()
            self.assertIn("Campaign worker limit · 3", text)
            self.assertIn("Build slots · 1", text)
            self.assertNotIn("Desk slots", text)
            self.assertIn("Fits available slots and paths · 3", text)
            suggestions = text.split("Queue suggestions")[1].split(end)[0]
            for key in tasks:
                self.assertIn(key, suggestions)

    def test_input_is_plain_text(self):
        self.state["events"] = [
            {"event": "stale event", "at": self.now.timestamp() - 86400},
            {"event": "assigned", "at": self.now.timestamp(), "detail": "<script>!\n[ref](file:///path)"}]
        report.render(self.root, self.state, self.now)
        for path in (self.page, self.daily):
            text = path.read_text()
            self.assertIn("&lt;script&gt;", text)
            self.assertNotIn("<script>!", text)
            self.assertNotIn("stale event", text)
        self.assertNotIn("[ref](", self.daily.read_text())

    def test_failure_preserves_prior_snapshot(self):
        report.render(self.root, self.state, self.now)
        with patch("report.os.replace", side_effect=OSError()), self.assertRaises(OSError):
            report.write(self.page, "replacement")
        self.assertIn("Roadmap progress", self.page.read_text())
        self.assertEqual(set(self.home.iterdir()), {self.page, self.daily.parent})


if __name__ == "__main__":
    unittest.main()
