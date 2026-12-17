import fcntl
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import patch

from allocation import LIMITS, POLICY, scope, work
from campaign import run
from controller import Campaign
from storage import persist, read


def sample(key, **kwargs):
    return {"id": key, "title": key, "status": "open", "stream": "service", "value": 50,
            "paths": [key], "requires": [], "blockers": [], "missing": [], "acceptance": ["verified"],
            "kind": "plan", "knowledge": "replay", "simulation": "demo", "hardware": "unknown",
            "implementation": "planned", "resource": "desk", **kwargs}


class CampaignTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "internal_use/tools/streams"
        self.root.mkdir(parents=True)
        self.c = Campaign(self.root)
        self.now = 3700
        self.seed([sample("one"), sample("two")])
        self.c.control("start", self.now)
        usage = patch("controller.shutil.disk_usage", return_value=Namespace(free=100 * 2**30))
        usage.start()
        self.addCleanup(usage.stop)

    def seed(self, rows):
        self.tasks = work.index(rows)
        persist(self.root / "backlog.json", {"tasks": rows})
        persist(self.c.folder / "scope.json", scope(self.tasks))
        persist(self.c.queuefile, work.schedule(self.tasks, {}, 1))

    def cycle(self):
        with self.c.locked():
            return self.c.begin(self.now)["token"]

    def command(self, name, token, task=None, **fields):
        args = Namespace(action=name, token=token, task=task, **fields)
        with patch("campaign.time.time", return_value=self.now):
            return run(self.c, args)

    def dispatch(self, slots=0):
        with self.c.locked():
            self.c.load()
            assignments = self.c.dispatch(self.now, slots)
            self.c.commit()
            return assignments

    def test_control_and_interrupt(self):
        token = self.cycle()
        self.dispatch()
        with self.assertRaises(ValueError):
            self.cycle()
        self.command("checkpoint", token, "one", note="Resume from saved report")
        self.c.control("pause", self.now)
        with self.assertRaises(ValueError):
            self.command("check", token)
        self.c.control("resume", self.now)
        with self.assertRaises(ValueError):
            self.command("check", token)
        token = self.cycle()
        self.now += LIMITS["idle_seconds"]
        with self.assertRaises(ValueError):
            self.command("check", token)
        self.cycle()
        self.c.control("stop", self.now)
        self.assertTrue(self.c.flag.exists())
        with self.assertRaises(ValueError):
            self.c.control("resume", self.now)
        with self.assertRaises(ValueError):
            self.cycle()
        self.c.control("start", self.now)
        self.assertFalse(self.c.flag.exists())
        with self.c.locked():
            result = self.c.begin(self.now)
            self.assertEqual(result["pending"]["one"]["note"], "Resume from saved report")
        self.c.flag.touch()
        with self.assertRaises(ValueError):
            self.command("check", result["token"])
        self.c.control("start", self.now)
        self.assertFalse(self.c.flag.exists())
        with self.assertRaises(ValueError):
            self.command("check", result["token"])

    def test_active_token_has_no_wall_clock_limit(self):
        token = self.cycle()
        self.dispatch()
        for _ in range(7):
            self.now += LIMITS["idle_seconds"] - 1
            reply = self.command("check", token, "one")
            self.assertEqual(reply["until"], self.now + LIMITS["idle_seconds"])
            with self.assertRaisesRegex(ValueError, "already active"):
                self.cycle()
        self.now += LIMITS["idle_seconds"]
        other = self.cycle()
        self.assertNotEqual(token, other)
        with self.assertRaises(ValueError):
            self.command("check", token)
        self.assertTrue(self.command("check", other, "one"))

    def test_owner_priority_is_subject_to_scope_and_prerequisites(self):
        self.seed([sample("one"), sample("two"), sample("three", requires=["one"]), sample("four")])
        entries = scope(self.tasks)
        entries["two"]["priority"] = 0
        for key in ("four", "three", "one"):
            entries[key]["first"] = True
        entries["one"]["identity"] = "stale"
        persist(self.c.folder / "scope.json", entries)
        self.assertEqual(list(self.dispatch()), ["four", "two"])

    def test_activity_renews_lease_and_updates_page(self):
        token = self.cycle()
        self.dispatch()
        self.now += 100
        self.command("focus", token, "one", note="Checking the restart path")
        self.assertIn("Checking the restart path", (self.c.folder / "index.html").read_text())
        self.assertEqual(read(self.c.statefile)["lease"]["until"], self.now + LIMITS["idle_seconds"])
        self.command("end", token)
        self.assertIn("Saved for later", (self.c.folder / "index.html").read_text())

    def test_recovery_drops_stale_activity_and_retires_lost_night(self):
        token = self.cycle()
        self.dispatch()
        self.command("focus", token, "one", note="Old step")
        self.now += LIMITS["idle_seconds"]
        receipt = self.c.folder / "nightly/1970-01-01.json"
        persist(receipt, dict(status="running", steps={"visual": {"status": "running"}}))
        self.cycle()
        self.assertEqual(read(receipt)["status"], "interrupted")
        self.assertEqual(read(receipt)["steps"]["visual"]["status"], "interrupted")
        self.assertNotIn("activity", read(self.c.statefile)["jobs"]["one"])

    def test_empty_dispatch_records_current_capacity(self):
        self.seed([sample("one", resource="build")])
        self.assertEqual(read(self.c.queuefile)["capacity"], 1)
        self.assertFalse(self.dispatch(0))
        self.assertEqual(read(self.c.queuefile)["capacity"], 0)

    def test_nightly_interlock(self):
        folder = self.c.folder / "nightly"
        folder.mkdir()
        with (folder / "nightly.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            with self.assertRaises(BlockingIOError):
                self.cycle()

    def test_allocations_and_exclusions(self):
        self.seed([sample("one", paths=["files"]), sample("two", paths=["files/a"]),
                   sample("three", resource="build"), sample("four", area="Firmware update"),
                   sample("five", implementation="N/A"), sample("six", status="excluded"),
                   sample("seven", requires=["one"]), sample("eight", blockers=["hardware"])])
        self.assertEqual(set(self.dispatch()), {"one"})
        self.assertEqual(set(self.dispatch(2)), {"three"})
        self.assertEqual(self.dispatch(2), {})
        self.assertEqual(set(read(self.c.queuefile)["claims"]), {"one", "three"})

    def test_modes_priority_and_scope(self):
        self.assertEqual(len(POLICY["modes"]), 8)
        self.assertEqual(len(POLICY["priorities"]), 9)
        self.seed([sample(k) for k in ("one", "two", "three", "four", "five")])
        approved = scope(self.tasks)
        approved["one"]["identity"] = "stale"
        approved["two"]["priority"] = 6
        approved["three"]["priority"] = 0
        del approved["five"]
        persist(self.c.folder / "scope.json", approved)
        self.c.control("redirect", self.now, "stabilisation")
        self.assertEqual(list(self.dispatch()), ["three"])
        self.c.control("redirect", self.now, "full-speed")
        self.assertEqual(list(self.dispatch()), ["four", "two"])

    def test_boundaries(self):
        self.seed([sample(f"item-{i}") for i in range(12)])
        token = self.cycle()
        for _ in range(5):
            assigned = self.dispatch()
            self.assertEqual(len(assigned), 2)
            for key in assigned:
                self.command("fail", token, key, note="First attempt")
                self.assertIn(key, read(self.c.queuefile)["claims"])
                self.command("fail", token, key, note="Retry exhausted")
                self.assertNotIn(key, read(self.c.queuefile)["claims"])
        with patch("controller.shutil.disk_usage", return_value=Namespace(free=2**30)):
            with self.assertRaises(ValueError):
                self.dispatch()
        self.assertEqual(len(self.dispatch()), 2)

    def test_observation_requires_independent_evidence(self):
        token = self.cycle()
        owner = self.dispatch()["one"]["owner"]
        with self.assertRaises(ValueError):
            self.command("observe", token, "one", reviewer=owner, note="Evidence")
        (self.root / "submissions").mkdir()
        persist(self.root / "submissions/one.json",
                dict(task="one", title="one", owner=owner, source="replay", observation="missing byte"))
        self.command("observe", token, "one", reviewer="reviewer", note="Confirmed")
        self.assertEqual(self.dispatch(), {})
        self.assertEqual(self.tasks["one"]["status"], "open")
        self.command("reopen", token, "one", note="new data", likely=None)
        self.assertEqual(list(self.dispatch()), ["one"])

    def test_interrupted_transaction(self):
        with self.c.locked():
            self.c.load()
            expected = self.c.dispatch(self.now, 0)
            with patch.object(self.c, "recover", side_effect=OSError("interrupted")), self.assertRaises(OSError):
                self.c.commit()
        self.assertTrue(self.c.journal.exists())
        other = Campaign(self.root)
        with other.locked():
            self.assertEqual(set(other.state["jobs"]), set(expected))
            self.assertEqual(read(other.queuefile)["claims"].keys(), expected.keys())
        self.assertFalse(self.c.journal.exists())

    def test_bad_assignment_cannot_be_reused(self):
        token = self.cycle()
        self.dispatch()
        queue = read(self.c.queuefile)
        queue["claims"]["one"]["owner"] = "someone"
        persist(self.c.queuefile, queue)
        with self.assertRaises(ValueError):
            self.command("check", token, "one")

    def test_research_scope_and_renewal(self):
        self.seed([sample("one", resource="build"), sample("two")])
        self.dispatch(1)
        token = self.cycle()
        with self.assertRaisesRegex(ValueError, "desk"):
            self.command("bind", token, "two", path=str(self.root))
        self.c.control("redirect", self.now, "research")
        self.assertEqual(set(read(self.c.queuefile)["claims"]), {"two"})
        self.assertEqual(self.dispatch(3), {})
        self.c.control("redirect", self.now, "autonomous")
        self.assertEqual(self.dispatch(0), {})
        self.assertEqual(set(self.dispatch(1)), {"one"})
        self.tasks["one"]["next_action"] = "Different work"
        persist(self.root / "backlog.json", {"tasks": list(self.tasks.values())})
        self.assertEqual(self.dispatch(1), {})
        self.assertNotIn("one", read(self.c.queuefile)["claims"])
        self.assertEqual(read(self.c.statefile)["jobs"]["one"]["phase"], "blocked")

    def test_suspended_review_cannot_move_to_different_assignment(self):
        self.seed([sample("one", resource="build")])
        owner = self.dispatch(1)["one"]["owner"]
        state = read(self.c.statefile)
        state["jobs"]["one"].update(phase="reviewed", pr=42, review={"verdict": "pass"})
        persist(self.c.statefile, state)
        self.c.control("redirect", self.now, "research")
        self.seed([sample("one", paths=["different"])])
        current = self.dispatch(0)["one"]
        self.assertEqual(current["phase"], "assigned")
        self.assertNotIn("review", current)
        self.assertNotEqual(current["owner"], owner)
        self.assertEqual(read(self.c.statefile)["archive"][0]["pr"], 42)

    def test_failed_rerun_revokes_review(self):
        self.dispatch()
        token = self.cycle()
        state = read(self.c.statefile)
        state["jobs"]["one"].update(phase="reviewed", review={"verdict": "pass"})
        persist(self.c.statefile, state)
        job = self.command("fail", token, "one", note="Regression")
        self.assertNotIn("review", job)
        self.assertEqual(job["phase"], "published")

    def test_failures_survive_reopening_and_a_third_needs_a_likely_scenario(self):
        token = self.cycle()
        self.dispatch()
        state = read(self.c.statefile)
        state["jobs"]["one"].update(phase="published", path="/checkout", pr=42)
        persist(self.c.statefile, state)
        self.command("fail", token, "one", note="First review")
        self.command("block", token, "one", note="Needs another path")
        self.command("reopen", token, "one", note="Path reserved", likely=None)
        self.assertEqual(read(self.c.statefile)["waiting"]["one"]["attempts"], 1)
        state = read(self.c.statefile)
        state["jobs"]["one"] = dict(state["waiting"].pop("one"), phase="blocked", attempts=2)
        persist(self.c.statefile, state)
        for likely in (None, "", "  "):
            with self.assertRaises(ValueError):
                self.command("reopen", token, "one", note="New evidence", likely=likely)
        self.command("reopen", token, "one", note="Fix the undo", likely="People undo a fan change")
        self.assertEqual(read(self.c.statefile)["waiting"]["one"]["attempts"], 1)

    def test_a_changed_scope_keeps_the_failed_attempt(self):
        self.seed([sample("one", resource="build")])
        self.dispatch(1)
        state = read(self.c.statefile)
        state["jobs"]["one"].update(attempts=1)
        persist(self.c.statefile, state)
        self.c.control("redirect", self.now, "research")
        self.seed([sample("one", paths=["different"])])
        self.assertEqual(self.dispatch(0)["one"]["attempts"], 1)

    def test_no_dispatch_before_activation(self):
        with self.assertRaises(ValueError):
            run(self.c, Namespace(action="begin"))


if __name__ == "__main__":
    unittest.main()
