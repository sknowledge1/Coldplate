import fcntl
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import patch

import nightly
from allocation import LIMITS, POLICY, identity, scope, work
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
        del entries["one"]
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

    def test_a_worker_outlives_the_cycle_that_lent_its_token(self):
        first = self.cycle()
        owner = self.dispatch()["one"]["owner"]
        worker = self.command("lend", first, "one")["token"]
        self.command("checkpoint", first, "one", note="Laptop job 7")
        self.command("end", first)
        with self.assertRaises(ValueError):
            self.command("check", first, "one")
        self.now += 1000
        self.command("focus", worker, "one", note="Testing the restart")
        self.assertIn("Testing the restart", (self.c.folder / "index.html").read_text())
        with self.c.locked():
            cycle = self.c.begin(self.now)
        self.assertEqual(cycle["pending"]["one"]["live"], self.now + LIMITS["idle_seconds"])
        self.assertEqual(cycle["pending"]["one"]["activity"], "Testing the restart")
        self.assertNotIn("live", cycle["pending"]["two"])
        self.assertNotIn(worker, str(cycle))
        with self.assertRaisesRegex(ValueError, "still live"):
            self.command("lend", cycle["token"], "one")
        self.assertEqual(self.dispatch(), {})
        self.command("end", cycle["token"])
        self.now += LIMITS["idle_seconds"] - 1
        self.assertEqual(self.command("check", worker, "one"),
                         {"nightly": False, "until": self.now + LIMITS["idle_seconds"]})
        self.command("checkpoint", worker, "one", note="Handover")
        self.command("end", worker, "one")
        state = read(self.c.statefile)
        self.assertEqual((state["jobs"]["one"]["note"], state["jobs"]["one"]["report"]), ("Laptop job 7", "Handover"))
        self.assertEqual((state["jobs"]["one"]["owner"], state["workers"], state["lease"]), (owner, {}, None))
        with self.assertRaises(ValueError):
            self.command("check", worker, "one")
        reviewer = self.command("lend", self.cycle(), "one")["token"]
        self.assertNotEqual(reviewer, worker)
        self.assertTrue(self.command("check", reviewer, "one"))

    def test_a_worker_token_only_covers_its_own_task(self):
        token = self.cycle()
        self.dispatch()
        worker = self.command("lend", token, "one")["token"]
        for task in (None, "two", "missing"):
            with self.assertRaisesRegex(ValueError, "another task"):
                self.command("check", worker, task)
        for name, fields in (("end", {}), ("dispatch", {}), ("lend", dict(task="two")), ("preflight", dict(task="one")),
                             ("publish", dict(task="one", pr=1)), ("handoff", dict(task="one")),
                             ("review", dict(task="one", reviewer="other", note="Checked")),
                             ("merged", dict(task="one", sha="0" * 40)), ("block", dict(task="one", note="Stop")),
                             ("observe", dict(task="one", reviewer="other", note="Checked"))):
            with patch("campaign.activation"), patch("campaign.work.capacity", return_value=1), \
                    patch("campaign.json.load"), self.assertRaisesRegex(ValueError, "another task"):
                self.command(name, worker, **fields)
        until = read(self.c.statefile)["lease"]["until"]
        self.now += 100
        self.command("check", worker, "one")
        self.assertEqual(read(self.c.statefile)["lease"]["until"], until)

    def test_a_silent_worker_expires_and_its_task_can_be_lent_again(self):
        token = self.cycle()
        self.dispatch()
        worker = self.command("lend", token, "one")["token"]
        self.command("end", token)
        self.now += LIMITS["idle_seconds"]
        with self.assertRaises(ValueError):
            self.command("check", worker, "one")
        with self.c.locked():
            cycle = self.c.begin(self.now)
        self.assertNotIn("live", cycle["pending"]["one"])
        self.command("lend", cycle["token"], "one")
        self.command("end", cycle["token"], "one")
        self.assertTrue(self.command("lend", cycle["token"], "one"))
        with self.assertRaises(ValueError):
            self.command("check", worker, "one")

    def test_a_worker_goes_on_while_a_lost_cycle_is_replaced(self):
        self.cycle()
        self.dispatch()
        with self.c.locked():
            self.c.load()
            worker = self.c.lend("one", self.now)["token"]
            self.c.commit()
        self.now += LIMITS["idle_seconds"] - 1
        self.command("check", worker, "one")
        self.now += 1
        token = self.cycle()
        self.assertTrue(self.command("check", worker, "one"))
        self.assertTrue(self.command("check", token))

    def test_control_and_a_block_stop_a_live_worker(self):
        for action, mode in (("pause", None), ("stop", None), ("redirect", "parity")):
            token = self.cycle()
            self.dispatch()
            worker = self.command("lend", token, "one")["token"]
            self.command("end", token)
            self.c.control(action, self.now, mode)
            if action != "redirect":
                self.c.control("resume" if action == "pause" else "start", self.now)
            with self.assertRaises(ValueError):
                self.command("check", worker, "one")
        token = self.cycle()
        worker = self.command("lend", token, "one")["token"]
        self.c.flag.touch()
        with self.assertRaisesRegex(ValueError, "stopped"):
            self.command("check", worker, "one")
        self.c.flag.unlink()
        self.command("block", token, "one", note="Needs a device")
        with self.assertRaises(ValueError):
            self.command("check", worker, "one")
        self.assertEqual(read(self.c.statefile)["workers"], {})

    def test_a_cycle_begun_before_workers_had_tokens_goes_on(self):
        token = self.cycle()
        self.dispatch()
        state = read(self.c.statefile)
        state.pop("workers", None)
        persist(self.c.statefile, state)
        self.command("checkpoint", token, "one", note="Old worker")
        self.assertEqual(read(self.c.statefile)["jobs"]["one"]["note"], "Old worker")
        self.assertTrue(self.command("lend", token, "one"))
        self.command("end", token)
        with patch("campaign.time.time", return_value=self.now):
            status = run(self.c, Namespace(action="status"))
        self.assertEqual((status["until"], len(status["workers"])), (None, 1))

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

    def test_a_queued_night_waits_for_a_live_worker(self):
        token = self.cycle()
        self.dispatch()
        worker = self.command("lend", token, "one")["token"]
        self.command("end", token)
        persist(self.c.folder / "nightly/request.json",
                dict(day="1970-01-01", epoch=read(self.c.statefile)["epoch"], status="queued"))
        with patch("nightly.time.time", return_value=self.now):
            self.assertTrue(nightly.developing(read(self.c.statefile)))
        with self.assertRaisesRegex(ValueError, "overnight"):
            self.cycle()
        self.assertTrue(self.command("check", worker, "one")["nightly"])
        self.command("checkpoint", worker, "one", note="Next step")
        self.command("end", worker, "one")
        with patch("nightly.time.time", return_value=self.now):
            self.assertFalse(nightly.developing(read(self.c.statefile)))

    def test_a_checkpoint_keeps_a_long_next_step_and_a_refusal_names_the_limit(self):
        token = self.cycle()
        self.dispatch()
        self.command("checkpoint", token, "one", note="x" * 4000)
        with self.assertRaisesRegex(ValueError, "4001 characters, the limit is 4000. Nothing was saved"):
            self.command("checkpoint", token, "one", note="y" * 4001)
        with self.assertRaisesRegex(ValueError, "1501 characters, the limit is 1500"):
            self.command("focus", token, "one", note="y" * 1501)
        with self.assertRaisesRegex(ValueError, "note is empty"):
            self.command("checkpoint", token, "one", note=" ")
        self.assertEqual(read(self.c.statefile)["jobs"]["one"]["note"], "x" * 4000)

    def test_a_queued_night_refuses_a_new_worker(self):
        token = self.cycle()
        self.dispatch()
        persist(self.c.folder / "nightly/request.json",
                dict(day="1970-01-01", epoch=read(self.c.statefile)["epoch"], status="queued"))
        with self.assertRaisesRegex(ValueError, "overnight"):
            self.command("lend", token, "one")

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
        del approved["one"]
        approved["two"]["priority"] = 6
        approved["three"]["priority"] = 0
        del approved["five"]
        persist(self.c.folder / "scope.json", approved)
        self.c.control("redirect", self.now, "stabilisation")
        self.assertEqual(list(self.dispatch()), ["three"])
        self.c.control("redirect", self.now, "full-speed")
        self.assertEqual(list(self.dispatch()), ["four", "two"])

    def test_rewording_a_task_keeps_its_approval(self):
        entries = {"one": {"identity": "from an older version", "priority": 2}}
        persist(self.c.folder / "scope.json", entries)
        rows = [sample("one", title="Clearer words", acceptance=["new link"], paths=["moved"]), sample("two")]
        persist(self.root / "backlog.json", {"tasks": rows})
        self.assertEqual(list(self.dispatch()), ["one"])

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

    def test_amend_reserves_one_file_until_release(self):
        self.seed([*self.build("a", "b"), sample("later", paths=["extra.rs"], value=1, resource="build")])
        token = self.cycle()
        before = self.dispatch(1)
        owner = before["a"]["owner"]
        state = read(self.c.statefile)
        for job in state["jobs"].values():
            job["preflight"] = {"head": "old"}
        persist(self.c.statefile, state)
        note = "The same control also uses this file"
        result = self.command("amend", token, "b", owner=owner, path="extra.rs", note=note)
        self.assertNotEqual(before["b"]["scope"], result["scope"])
        self.assertEqual(result["attempts"], 0)
        state = read(self.c.statefile)
        self.assertEqual(state["events"][-1]["detail"], dict(owner=owner, path="extra.rs", reason=note))
        self.assertTrue(all("preflight" not in job for job in state["jobs"].values()))
        self.command("check", token, "a")
        queue = work.schedule(self.tasks, read(self.c.queuefile), 4)
        self.assertFalse(queue["selected"])
        self.c.control("redirect", self.now, "full-speed")
        self.assertFalse(self.dispatch(2))
        self.c.control("redirect", self.now, "hardware-lab")
        self.c.control("redirect", self.now, "full-speed")
        resumed = self.dispatch(2)
        self.assertEqual(set(resumed), {"a", "b"})
        self.assertEqual(resumed["b"]["paths"], ["demo.rs", "extra.rs"])
        self.assertEqual(resumed["b"]["owner"], owner)
        self.command("block", self.cycle(), "b", note="Wait for hardware")
        self.assertEqual(set(self.dispatch(2)), {"later"})

    def test_a_resumed_bundle_cannot_take_back_a_file_now_in_use(self):
        self.seed([*self.build("a", "b"), sample("later", paths=["extra.rs"], value=1, resource="build")])
        token = self.cycle()
        owner = self.dispatch(1)["a"]["owner"]
        self.command("amend", token, "b", owner=owner, path="extra.rs", note="The second setting uses this file")
        self.c.control("redirect", self.now, "hardware-lab")
        self.prioritise(later=0)
        self.c.control("redirect", self.now, "full-speed")
        resumed = self.dispatch(2)
        self.assertEqual(set(resumed), {"a", "later"})
        self.assertEqual(resumed["a"]["owner"], owner)
        self.assertEqual(read(self.c.statefile)["waiting"]["b"]["extra_paths"], ["extra.rs"])

    def test_amend_refuses_conflicts_and_stale_authority(self):
        self.seed([*self.build("a"), sample("desk", paths=["shared"])])
        token = self.cycle()
        owner = self.dispatch(1)["a"]["owner"]
        worker = self.command("lend", token, "a")["token"]
        before = read(self.c.queuefile)

        def refused(who=token, **args):
            fields = dict(owner=owner, path="new.rs", note="Test the same control") | args
            with self.assertRaises(ValueError):
                self.command("amend", who, "a", **fields)
            self.assertEqual(read(self.c.queuefile), before)
            self.assertNotIn("extra_paths", read(self.c.statefile)["jobs"]["a"])

        refused(worker)
        refused(owner="someone")
        refused(note=" ")
        for path in ("shared/x.rs", "demo.rs", "/tmp", "../file", "./", "x/../file", "dir/", "a#b"):
            refused(path=path)
        self.c.flag.touch()
        refused()
        self.c.flag.unlink()
        state = read(self.c.statefile)
        state["jobs"]["a"].update(phase="published", pr=42)
        persist(self.c.statefile, state)
        refused()
        state["jobs"]["a"].update(phase="working")
        del state["jobs"]["a"]["pr"]
        persist(self.c.statefile, state)
        persist(self.c.folder / "scope.json", {})
        refused()
        persist(self.c.folder / "scope.json", scope(self.tasks))
        self.now += LIMITS["idle_seconds"]
        refused()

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

    def build(self, *keys, **fields):
        return [sample(key, **{"resource": "build", "paths": ["demo.rs"], **fields}) for key in keys]

    def test_overlapping_tasks_of_one_area_share_one_seat_and_build_slot(self):
        self.seed([*self.build("d1", "d2", "d3", "d4", "d5"), *self.build("other", stream="integration"),
                   sample("lone", resource="build")])
        self.c.control("redirect", self.now, "full-speed")
        assigned = self.dispatch(2)
        self.assertEqual(set(assigned), {"d1", "d2", "d3", "d4", "lone"})
        jobs = read(self.c.statefile)["jobs"]
        self.assertEqual(jobs["d1"]["bundle"], ["d1", "d2", "d3", "d4"])
        for key in ("d2", "d3", "d4"):
            self.assertEqual(jobs[key]["bundle"], jobs["d1"]["bundle"])
            self.assertEqual((jobs[key]["owner"], jobs[key]["branch"]), (jobs["d1"]["owner"], jobs["d1"]["branch"]))
        self.assertNotIn("bundle", jobs["lone"])
        self.assertEqual(len(read(self.c.queuefile)["claims"]), 5)
        self.assertEqual(self.dispatch(2), {})

    def test_a_second_build_starts_when_free_memory_holds_one_more(self):
        self.seed([sample(key, resource="build") for key in ("one", "three", "two")])
        self.assertEqual(list(self.dispatch(1)), ["one"])
        self.assertEqual(self.dispatch(1), {})
        self.c.control("redirect", self.now, "full-speed")
        self.assertEqual(self.dispatch(0), {})
        self.assertEqual(len(self.dispatch(1)), 1)
        self.assertEqual(self.dispatch(2), {})
        self.assertEqual(len(read(self.c.queuefile)["claims"]), 2)

    def test_a_bundle_admits_only_approved_ready_work(self):
        self.seed([*self.build("d1", "d2", "d3", "d4", "d5"), sample("pre"), sample("desk", paths=["demo.rs"])])
        entries = scope(self.tasks)
        del entries["d2"], entries["d5"]
        persist(self.c.folder / "scope.json", entries)
        rows = list(self.tasks.values())
        rows[2]["blockers"] = ["hardware"]
        rows[3]["requires"] = ["pre"]
        persist(self.root / "backlog.json", {"tasks": rows})
        entries["d4"] = scope(work.index(rows))["d4"]
        persist(self.c.folder / "scope.json", entries)
        self.assertEqual(set(self.dispatch(1)), {"d1", "pre"})
        self.assertNotIn("bundle", read(self.c.statefile)["jobs"]["d1"])

    def test_join_before_publication_only(self):
        rows = self.build("d1", "d2", "d3", "d4", "d5")
        for row in rows[1:]:
            row["blockers"] = ["hardware"]
        self.seed([*rows, *self.build("other", stream="integration"), sample("lone", resource="build")])
        token = self.cycle()
        self.assertEqual(set(self.dispatch(1)), {"d1"})
        for row in rows:
            row["blockers"] = []
        persist(self.root / "backlog.json", {"tasks": [*rows, *self.build("other", stream="integration"),
                                                      sample("lone", resource="build")]})
        for key in ("other", "lone", "d1"):
            with self.assertRaises(ValueError):
                self.command("join", token, key, lead="d1")
        job = self.command("join", token, "d2", lead="d1")
        self.assertEqual(job["owner"], read(self.c.statefile)["jobs"]["d1"]["owner"])
        self.command("join", token, "d3", lead="d2")
        self.command("join", token, "d4", lead="d1")
        with self.assertRaisesRegex(ValueError, "full"):
            self.command("join", token, "d5", lead="d1")
        self.command("checkpoint", token, "d3", note="Shared step")
        state = read(self.c.statefile)
        self.assertEqual({state["jobs"][k]["note"] for k in ("d1", "d2", "d3", "d4")}, {"Shared step"})
        self.assertEqual(state["jobs"]["d4"]["bundle"], ["d1", "d2", "d3", "d4"])
        self.command("block", token, "d4", note="Needs a device")
        state = read(self.c.statefile)
        self.assertEqual(state["jobs"]["d1"]["bundle"], ["d1", "d2", "d3"])
        for key in ("d1", "d2", "d3"):
            state["jobs"][key].update(phase="published", pr=42)
        persist(self.c.statefile, state)
        with self.assertRaisesRegex(ValueError, "published"):
            self.command("join", token, "d5", lead="d1")

    def test_one_member_leaves_and_failures_count_for_each(self):
        self.seed(self.build("d1", "d2", "d3"))
        token = self.cycle()
        self.dispatch(1)
        self.command("block", token, "d2", note="Outside this change")
        state = read(self.c.statefile)
        self.assertEqual(state["jobs"]["d2"]["phase"], "blocked")
        self.assertNotIn("bundle", state["jobs"]["d2"])
        self.assertEqual(state["jobs"]["d1"]["bundle"], ["d1", "d3"])
        self.assertEqual(set(read(self.c.queuefile)["claims"]), {"d1", "d3"})
        state["jobs"]["d3"]["attempts"] = 1
        persist(self.c.statefile, state)
        self.command("fail", token, "d1", note="Review found a fault")
        state = read(self.c.statefile)
        self.assertEqual((state["jobs"]["d1"]["attempts"], state["jobs"]["d3"]["attempts"]), (1, 2))
        self.assertEqual((state["jobs"]["d1"]["phase"], state["jobs"]["d3"]["phase"]), ("assigned", "blocked"))
        self.assertEqual(state["jobs"]["d1"]["bundle"], ["d1"])
        self.assertNotIn("bundle", state["jobs"]["d3"])
        self.assertEqual(set(read(self.c.queuefile)["claims"]), {"d1"})

    def test_a_chain_on_one_file_ships_in_dependency_order(self):
        rows = [*self.build("d1"), *self.build("d3", requires=["d2"]), *self.build("d2", requires=["d1"]),
                *self.build("d4", requires=["pre"]),
                sample("pre", resource="build", paths=["other.rs"], blockers=["hardware"])]
        self.seed(rows)
        token = self.cycle()
        self.assertEqual(set(self.dispatch(1)), {"d1", "d2", "d3"})
        self.assertEqual(read(self.c.statefile)["jobs"]["d1"]["bundle"], ["d1", "d2", "d3"])
        queue = read(self.c.queuefile)
        self.assertNotIn("d2", queue["blocked"])
        self.assertIn("d4", queue["blocked"])
        self.command("checkpoint", token, "d3", note="All three")
        self.assertEqual(self.dispatch(1), {})
        self.assertEqual(set(read(self.c.queuefile)["claims"]), {"d1", "d2", "d3"})

    def test_join_admits_a_task_waiting_only_on_the_assignment(self):
        rows = [*self.build("d1"), *self.build("d2", requires=["d1"], blockers=["hardware"]),
                *self.build("d3", requires=["pre"]),
                sample("pre", resource="build", paths=["other.rs"], blockers=["hardware"])]
        self.seed(rows)
        token = self.cycle()
        self.assertEqual(set(self.dispatch(1)), {"d1"})
        rows[1]["blockers"] = []
        persist(self.root / "backlog.json", {"tasks": rows})
        with self.assertRaisesRegex(ValueError, "outside"):
            self.command("join", token, "d3", lead="d1")
        self.command("join", token, "d2", lead="d1")
        self.assertEqual(read(self.c.statefile)["jobs"]["d2"]["bundle"], ["d1", "d2"])

    def test_join_refuses_paths_held_by_another_assignment(self):
        rows = [*self.build("d1"), *self.build("d2", paths=["demo.rs", "shared.rs"], blockers=["hardware"]),
                sample("desk", paths=["shared.rs"])]
        self.seed(rows)
        token = self.cycle()
        self.assertEqual(set(self.dispatch(1)), {"d1", "desk"})
        rows[1]["blockers"] = []
        persist(self.root / "backlog.json", {"tasks": rows})
        with self.assertRaisesRegex(ValueError, "another assignment"):
            self.command("join", token, "d2", lead="d1")

    def test_releasing_a_prerequisite_releases_what_needs_it(self):
        self.seed([*self.build("d1"), *self.build("d2", requires=["d1"]), *self.build("d3", requires=["d2"]),
                   *self.build("d4")])
        token = self.cycle()
        self.dispatch(1)
        self.command("block", token, "d2", note="Needs a device")
        state = read(self.c.statefile)
        self.assertEqual(state["jobs"]["d2"]["phase"], "blocked")
        self.assertNotIn("d3", state["jobs"])
        self.assertNotIn("bundle", state["waiting"]["d3"])
        self.assertEqual(state["jobs"]["d1"]["bundle"], ["d1", "d4"])
        self.assertEqual(set(read(self.c.queuefile)["claims"]), {"d1", "d4"})
        state["jobs"]["d1"]["attempts"] = 1
        persist(self.c.statefile, state)
        self.command("fail", token, "d4", note="Review found a fault")
        state = read(self.c.statefile)
        self.assertEqual((state["jobs"]["d1"]["phase"], state["jobs"]["d4"]["phase"]), ("blocked", "assigned"))
        self.assertEqual((state["jobs"]["d1"]["attempts"], state["jobs"]["d4"]["attempts"]), (2, 1))
        self.assertEqual(state["jobs"]["d4"]["bundle"], ["d4"])
        self.assertEqual(set(read(self.c.queuefile)["claims"]), {"d4"})

    def test_failure_at_the_limit_releases_dependents_after_counting(self):
        self.seed([*self.build("d1"), *self.build("d2", requires=["d1"])])
        token = self.cycle()
        self.dispatch(1)
        state = read(self.c.statefile)
        state["jobs"]["d1"]["attempts"] = 1
        persist(self.c.statefile, state)
        self.command("fail", token, "d2", note="Review found a fault")
        state = read(self.c.statefile)
        self.assertEqual(state["jobs"]["d1"]["phase"], "blocked")
        self.assertEqual(state["waiting"]["d2"]["attempts"], 1)
        self.assertFalse(read(self.c.queuefile)["claims"])
        self.assertEqual(self.dispatch(1), {})

    def test_a_suspended_member_takes_the_review_of_the_rest(self):
        self.seed(self.build("d1", "d2"))
        self.dispatch(1)
        state = read(self.c.statefile)
        for key in ("d1", "d2"):
            state["jobs"][key].update(phase="reviewed", pr=42, path="/checkout", review={"verdict": "pass"},
                                      receipt={"number": 42})
        persist(self.c.statefile, state)
        entries = read(self.c.folder / "scope.json")
        entries["d1"]["priority"], entries["d2"]["priority"] = 5, 0
        persist(self.c.folder / "scope.json", entries)
        self.c.control("redirect", self.now, "stabilisation")
        self.dispatch(1)
        token = self.cycle()
        state = read(self.c.statefile)
        for job in (state["waiting"]["d1"], state["jobs"]["d2"]):
            self.assertEqual((job["phase"], job["pr"]), ("published", 42))
            self.assertFalse({"review", "receipt"} & set(job))
        self.assertNotIn("bundle", state["waiting"]["d1"])
        self.assertEqual(state["jobs"]["d2"]["bundle"], ["d2"])
        for action, fields in (("merged", {"sha": "0" * 40}), ("handoff", {})):
            with self.assertRaisesRegex(ValueError, "review"):
                with patch("campaign.json.load", return_value={}):
                    self.command(action, token, "d2", **fields)

    def test_a_bound_waiting_task_keeps_its_own_branch(self):
        rows = self.build("d1", "d2")
        self.seed(rows)
        own = dict(phase="working", owner="worker-bbbbbbbbbb", branch="roadmap/d2-bbbbbbbbbb", path="/checkout",
                   attempts=0, note="Saved", scope=identity(self.tasks["d2"]), title="d2", resource="build")
        state = read(self.c.statefile)
        state["waiting"] = {"d2": own}
        persist(self.c.statefile, state)
        self.assertEqual(set(self.dispatch(1)), {"d1"})
        state = read(self.c.statefile)
        self.assertNotIn("bundle", state["jobs"]["d1"])
        self.assertEqual(state["waiting"]["d2"], own)
        token = self.cycle()
        with self.assertRaisesRegex(ValueError, "ready"):
            self.command("join", token, "d2", lead="d1")
        state = read(self.c.statefile)
        del state["waiting"]["d2"]["path"]
        persist(self.c.statefile, state)
        self.command("join", token, "d2", lead="d1")
        self.assertEqual(read(self.c.statefile)["jobs"]["d2"]["bundle"], ["d1", "d2"])

    def restore(self, **fields):
        self.seed(self.build("d1", "d2"))
        lead = {"phase": "working", "owner": "worker-aaaaaaaaaa", "branch": "roadmap/d1-aaaaaaaaaa",
                "path": "/checkout", "attempts": 0, "note": "Saved", "title": "d1", "resource": "build",
                "scope": identity(self.tasks["d1"]), **fields}
        state = read(self.c.statefile)
        state["waiting"] = {"d1": lead}
        persist(self.c.statefile, state)
        return lead

    def test_a_published_lead_takes_no_new_member(self):
        for phase in ("working", "published", "reviewed"):
            with self.subTest(phase=phase):
                self.setUp()
                lead = self.restore(phase=phase, pr=42)
                self.assertEqual(set(self.dispatch(1)), {"d1"})
                state = read(self.c.statefile)
                self.assertEqual({k: state["jobs"]["d1"][k] for k in lead}, lead)
                self.assertNotIn("d2", state["jobs"])
                with self.assertRaisesRegex(ValueError, "published"):
                    self.command("join", self.cycle(), "d2", lead="d1")

    def test_a_restored_lead_with_its_own_checkout_takes_members(self):
        lead = self.restore()
        self.assertEqual(set(self.dispatch(1)), {"d1", "d2"})
        jobs = read(self.c.statefile)["jobs"]
        self.assertEqual({k: jobs["d1"][k] for k in lead}, lead)
        self.assertEqual({k: jobs["d2"][k] for k in ("owner", "branch", "path", "phase")},
                         {k: lead[k] for k in ("owner", "branch", "path", "phase")})
        self.assertEqual(jobs["d1"]["bundle"], ["d1", "d2"])

    def suspend_all(self, mode="autonomous", **fields):
        state = read(self.c.statefile)
        for job in state["jobs"].values():
            job.update({"phase": "working", "path": "/checkout", **fields})
        persist(self.c.statefile, state)
        self.c.control("redirect", self.now, "hardware-lab")
        self.c.control("redirect", self.now, mode)
        return {k: {f: v for f, v in job.items() if f != "updated"} for k, job in state["jobs"].items()}

    def unchanged(self, before):
        jobs = read(self.c.statefile)["jobs"]
        self.assertEqual({k: {f: v for f, v in jobs[k].items() if f != "updated"} for k in before}, before)
        claims = read(self.c.queuefile)["claims"]
        self.assertEqual({k: claims[k]["owner"] for k in before}, {k: job["owner"] for k, job in before.items()})

    def test_a_suspended_bundle_comes_back_whole(self):
        rows = [*self.build("d1"), *self.build("d2", requires=["d1"]), *self.build("d9", blockers=["hardware"])]
        self.seed(rows)
        self.dispatch(1)
        before = self.suspend_all()
        state = read(self.c.statefile)
        self.assertEqual(state["waiting"]["d2"]["bundle"], ["d1", "d2"])
        rows[2]["blockers"] = []
        persist(self.root / "backlog.json", {"tasks": rows})
        stranger = dict(phase="working", owner="worker-ffffffffff", branch="roadmap/d9-ffffffffff", path="/other",
                        attempts=0, note="Saved", scope=identity(self.tasks["d9"]),
                        title="d9", resource="build")
        state["waiting"]["d9"] = stranger
        persist(self.c.statefile, state)
        self.assertEqual(set(self.dispatch(1)), {"d1", "d2"})
        self.unchanged(before)
        self.assertEqual(read(self.c.statefile)["waiting"], {"d9": stranger})

    def test_a_reviewed_bundle_keeps_its_review_as_a_reviewed_task_does(self):
        self.seed([*self.build("d1", "d2"), sample("lone", resource="build", paths=["lone.rs"])])
        self.c.control("redirect", self.now, "full-speed")
        self.assertEqual(set(self.dispatch(2)), {"d1", "d2", "lone"})
        before = self.suspend_all("full-speed", phase="reviewed", pr=42, review={"verdict": "pass"},
                                  receipt={"number": 42})
        self.assertEqual(set(self.dispatch(2)), {"d1", "d2", "lone"})
        self.unchanged(before)

    def test_a_member_missing_at_the_restore_has_left(self):
        rows = [sample("d1", resource="build", paths=["a.rs", "b.rs"]), *self.build("d2", paths=["a.rs"]),
                *self.build("d4", paths=["a.rs"], requires=["d1"]), *self.build("d3", paths=["b.rs"])]
        self.seed(rows)
        self.assertEqual(set(self.dispatch(1)), {"d1", "d2", "d3", "d4"})
        owner = read(self.c.statefile)["jobs"]["d1"]["owner"]
        self.suspend_all("full-speed", phase="reviewed", pr=42, review={"verdict": "pass"}, receipt={"number": 42},
                         attempts=1)
        for row in (rows[0], rows[3]):
            row["blockers"] = ["hardware"]
        persist(self.root / "backlog.json", {"tasks": rows})
        self.assertEqual(set(self.dispatch(2)), {"d2"})
        state = read(self.c.statefile)
        job = state["jobs"]["d2"]
        self.assertEqual((job["owner"], job["phase"], job["pr"], job["bundle"]), (owner, "published", 42, ["d2"]))
        self.assertFalse({"review", "receipt"} & set(job))
        self.assertEqual([e["detail"] for e in state["events"] if e["event"] == "left"], ["d1", "d3", "d4"])
        self.assertFalse(any("bundle" in state["waiting"][k] for k in ("d1", "d3", "d4")))
        rows[3]["blockers"] = []
        persist(self.root / "backlog.json", {"tasks": rows})
        job = self.dispatch(2)["d3"]
        self.assertNotEqual(job["owner"], owner)
        self.assertEqual((job["phase"], job["attempts"]), ("assigned", 1))
        self.assertFalse({"path", "pr", "bundle"} & set(job))

    def test_the_restored_bundle_does_not_depend_on_rank(self):
        self.seed(self.build("d1", "d2"))
        self.dispatch(1)
        before = self.suspend_all()
        entries = read(self.c.folder / "scope.json")
        entries["d2"]["first"] = True
        persist(self.c.folder / "scope.json", entries)
        self.dispatch(1)
        self.unchanged(before)

    def prioritise(self, **ranks):
        entries = read(self.c.folder / "scope.json")
        for key, rank in ranks.items():
            entries[key]["priority"] = rank
        persist(self.c.folder / "scope.json", entries)

    def test_a_leaver_never_takes_the_branch_of_a_waiting_bundle(self):
        self.seed(self.build("d1", "d2", "d3"))
        self.dispatch(1)
        state = read(self.c.statefile)
        for job in state["jobs"].values():
            job.update(phase="working", path="/checkout")
        persist(self.c.statefile, state)
        owner = state["jobs"]["d1"]["owner"]
        self.prioritise(d1=0, d2=0, d3=5)
        self.c.control("redirect", self.now, "stabilisation")
        self.c.control("redirect", self.now, "hardware-lab")
        waiting = read(self.c.statefile)["waiting"]
        self.assertEqual((waiting["d1"]["bundle"], "bundle" in waiting["d3"]), (["d1", "d2"], False))
        self.prioritise(d1=5, d2=5, d3=0)
        self.c.control("redirect", self.now, "stabilisation")
        job = self.dispatch(1)["d3"]
        self.assertNotEqual(job["owner"], owner)
        self.assertFalse({"path", "bundle"} & set(job))

    def test_a_leaver_never_takes_the_branch_of_an_archived_job(self):
        self.seed(self.build("d1", "d3"))
        state = read(self.c.statefile)
        state["archive"] = [dict(task="d1", phase="working", owner="worker-aaaaaaaaaa", path="/checkout")]
        state["waiting"] = {"d3": dict(phase="working", owner="worker-aaaaaaaaaa", branch="roadmap/d1-aaaaaaaaaa",
                                       path="/checkout", attempts=1, note="Saved", scope=identity(self.tasks["d3"]), title="d3",
                                       resource="build")}
        persist(self.c.statefile, state)
        self.seed([*self.build("d1", blockers=["hardware"]), *self.build("d3")])
        job = self.dispatch(1)["d3"]
        self.assertNotEqual(job["owner"], "worker-aaaaaaaaaa")
        self.assertEqual(job["attempts"], 1)
        self.assertNotIn("path", job)

    def test_a_changed_member_rejoins_as_a_new_member(self):
        rows = self.build("d1", "d2")
        self.seed(rows)
        self.dispatch(1)
        self.c.control("redirect", self.now, "hardware-lab")
        rows[1].update(title="d2 new", next_action="new action")
        self.seed(rows)
        self.c.control("redirect", self.now, "autonomous")
        jobs = self.dispatch(1)
        state = read(self.c.statefile)
        self.assertEqual((jobs["d2"]["title"], jobs["d2"]["note"]), ("d2 new", "new action"))
        self.assertEqual((jobs["d2"]["owner"], jobs["d2"]["bundle"]), (jobs["d1"]["owner"], ["d1", "d2"]))
        self.assertEqual([(e["task"], e["detail"]) for e in state["events"] if e["event"] == "left"], [("d1", "d2")])
        self.assertEqual([(j["task"], j["title"]) for j in state["archive"]], [("d2", "d2")])

    def test_state_without_bundles_keeps_its_assignments(self):
        self.seed([sample("one", resource="build"), sample("two", value=60), sample("three")])
        queue = read(self.c.queuefile)
        queue["claims"]["one"] = {"task": self.tasks["one"], "owner": "worker-aaaaaaaaaa"}
        persist(self.c.queuefile, queue)
        old = dict(status="running", epoch=1, mode="autonomous", lease=None, events=[], jobs={
            "one": dict(phase="working", owner="worker-aaaaaaaaaa", branch="roadmap/one-aaaaaaaaaa", attempts=0,
                        note="Saved", scope=identity(self.tasks["one"]), title="one", resource="build", updated=1),
            "done": dict(phase="merged", owner="worker-cccccccccc", branch="roadmap/done-cccccccccc", attempts=0,
                         pr=7, merged="0" * 40, updated=1)},
            waiting={"two": dict(phase="assigned", owner="worker-bbbbbbbbbb", branch="roadmap/two-bbbbbbbbbb",
                                 attempts=1, note="Resume", scope=identity(self.tasks["two"]))})
        persist(self.c.statefile, old)
        self.assertEqual(list(self.dispatch(1)), ["two"])
        state = read(self.c.statefile)
        self.assertEqual(state["jobs"]["two"]["owner"], "worker-bbbbbbbbbb")
        self.assertEqual(state["jobs"]["one"], old["jobs"]["one"])
        self.assertNotIn("archive", state)
        self.assertFalse(any("bundle" in job for job in state["jobs"].values()))

    def test_no_dispatch_before_activation(self):
        with self.assertRaises(ValueError):
            run(self.c, Namespace(action="begin"))


if __name__ == "__main__":
    unittest.main()
