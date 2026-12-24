import io
import json
import os
from contextlib import redirect_stdout
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from evidence import collect, submit
from ledger import record, measurements
from issue import prepare
from combine import git, plan, run
from import_plan import actions, graph, task
from progress import summary
from work import AREAS, capacity, index, schedule, save, overlap


def item(key, stream="service", path=None, **extra):
    return task(key, key, stream, [path or key], **extra)


class Planning(unittest.TestCase):
    def test_a_reworded_plan_item_can_keep_its_id(self):
        plan = "### 1. Service\n- [ ] Save fans [notes](x.md)\n"
        old, = actions(plan, [])
        new, = actions(plan.replace("Save fans [notes](x.md)", "Save every fan [guide](y.md) {#" + old["id"] + "}"), [])
        self.assertEqual((new["id"], new["title"]), (old["id"], "Save every fan"))
        self.assertNotIn("{#", new["knowledge"])

    def test_ownership_and_capacity(self):
        self.assertEqual(len(AREAS), 12)
        records = index([item("a", path="x", value=99), item("b", "window", "x/y"),
                         item("c", "service"), item("d", "lighting")])
        self.assertEqual(schedule(records, {}, 2)["selected"], ["a", "c"])
        self.assertEqual(schedule(records, {}, 0)["selected"], [])
        result = schedule(records, {}, 2, {"service": "first", "lighting": "first"})
        self.assertEqual(list(result["claims"]), ["a"])
        self.assertEqual(schedule(records, result, 2)["selected"], ["c"])
        records["a"] = item("a", value=98)
        with self.assertRaises(ValueError):
            schedule(records, result, 2)

    def test_capacity_follows_the_cargo_slots(self):
        with patch.dict(os.environ, {"COLDPLATE_CARGO_RESERVE_GIB": "0", "COLDPLATE_CARGO_BUILD_GIB": "1",
                                     "COLDPLATE_CARGO_MAX_SLOTS": "1"}):
            self.assertIn(capacity(), (0, 1))
        with patch.dict(os.environ, {"COLDPLATE_CARGO_RESERVE_GIB": "100000"}):
            self.assertEqual(capacity(), 0)

    def test_shared_stream(self):
        records = index([item("a", path="x#power"), item("b", path="x#speed"), item("c", path="x"),
                         item("d", resource="desk")])
        self.assertEqual(schedule(records, {}, 0)["selected"], ["d"])
        self.assertEqual(schedule(records, {}, 3)["selected"], ["a", "b", "d"])
        self.assertTrue(overlap(["src"], ["src/one.rs#mode"]))
        self.assertTrue(overlap(["src/x#mode"], ["src/x#mode"]))
        self.assertEqual(schedule(records, {}, 2, {"service": ["one", "two"]})["claims"]["b"]["owner"], "two")

    def test_templates(self):
        self.assertIn("puts them back", prepare("report", 1)["body"])
        self.assertIn("unchanged", prepare("screenshot", 1)["body"])
        self.assertTrue(prepare("close", 1, "a"*40, True)["close"])
        for args in [("close", 1, "a"*40), ("update", 1, "bad"), ("write", 1), ("report", 0)]:
            with self.assertRaises(ValueError):
                prepare(*args)

    def test_ready_after_dependency(self):
        records = index([item("a", requires=["b"]), item("b"), item("c", blockers=["hardware"])])
        before = schedule(records, {}, 4)
        self.assertEqual(before["ready"], ["b"])
        records["b"]["status"] = "done"
        after = schedule(records, before, 4, {"service": "operator"})
        self.assertEqual(after["newly_unblocked"], ["a"])
        self.assertEqual(list(after["claims"]), ["a"])

    def test_one_owner_may_hold_a_task_and_its_prerequisite(self):
        records = index([item("a"), item("b", requires=["a"])])
        held = {"claims": {k: {"owner": "bundle", "task": records[k]} for k in ("a", "b")}}
        result = schedule(records, held, 1)
        self.assertEqual((result["ready"], result["blocked"]), ([], {}))
        held["claims"]["b"]["owner"] = "other"
        with self.assertRaisesRegex(ValueError, "prerequisites"):
            schedule(records, held, 1)

    def test_bad_graph(self):
        for tasks in ([item("a", requires=["b"])], [item("a"), item("a")],
                      [item("a", requires=["b"]), item("b", requires=["a"])],
                      [item("a", path="../outside")], [item("a", stream="missing")]):
            with self.assertRaises(ValueError):
                index(tasks)


class Inputs(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)

    def test_evidence_and_timings(self):
        graph = self.root / "tasks.json"
        data = {"tasks": [item("a"), item("b")]}
        save(graph, data)
        save(graph.with_suffix(".queue.json"), schedule(index(data["tasks"]), {}, 2, {"service": ["one", "two"]}))
        for key, owner in (("a", "one"), ("b", "two")):
            submit(graph, key, owner, "observed", "run")
        with self.assertRaises(ValueError):
            submit(graph, "a", "two", "overwritten", "run")
        self.assertEqual(len(collect(data, self.root / "submissions")["service"]), 2)
        path = self.root / "events"
        for at, event in enumerate(("started", "failed", "released", "started", "approval",
                                    "authorised", "conflict", "resolved", "implemented", "merged")):
            record(path, "a", event, at=at, owner=str(at))
        stats = measurements(path)
        self.assertEqual(stats["failed_attempts"], ["a"])
        self.assertEqual(stats["reassigned_tasks"], ["a"])
        self.assertEqual(stats["intervals"]["implemented"][0]["seconds"], 5)
        self.assertEqual(stats["intervals"]["merged"][0]["seconds"], 1)
        self.assertEqual(stats["pending"], [])

    def test_both_product_tables(self):
        header = ["Product", "Detected", "Sensor readings", "Save to device", "Overview page",
                  "Firmware update", "Factory reset", "Notes"]
        data = [["Current"], header, ["First", "Implemented", "Testing", "N/A"],
                ["Past"], header, ["Second", None]]
        tracker = ("| 3 | [First](../parity/matrix/one.md) | 2 | Listed | read |\n"
                   "| 6 | [Second](../parity/matrix/one.md) | 3 | Identify | unknown |\n")
        (self.root / "one.md").write_text(
            "| Area | Feature | Reference | Protocol | CLI | Window | Demo | Tested | Gap |\n"
            "|---|---|---|---|---|---|---|---|---|\n"
            "| Sensor readings | Flow | yes | seen | yes | yes | yes | simulated | physical |\n")
        records = index(graph(data, tracker, self.root, {})["tasks"])
        self.assertEqual(records["first.detected"]["hardware"], "verified")
        self.assertEqual(records["first.sensor-readings"]["hardware"], "unknown")
        self.assertEqual(records["first.sensor-readings"]["missing"], ["physical"])
        self.assertEqual(records["second.overview-page"]["requires"], ["second.detected", "second.sensor-readings"])
        for key in ("first.save-to-device", "first.firmware-update", "second.factory-reset"):
            self.assertEqual(records[key]["status"], "excluded")
            with self.assertRaises(ValueError):
                graph(data, tracker, self.root, {key: {"reason": "test", "status": "open"}})
        data[2][0] = "Renamed"
        with self.assertRaises(ValueError):
            graph(data, tracker, self.root, {})

    def test_evidence_does_not_turn_into_hardware(self):
        build = self.root / "run"
        build.mkdir()
        result = {"status": "passed", "source": {"head": "abc"}, "outcomes": [
            {"id": name, "status": "passed"} for name in ("build", "pair-light", "pair-dark")]}
        (build / "result.json").write_text(json.dumps(result))
        graph_data = {"tasks": [item("a", blockers=["hardware"]), item("b", blockers=["hardware", "layout"]),
                                item("c", blockers=["hardware"], requires=["a"])]}
        delay = {"id": "run", "category": "build", "evidence": "clock", "seconds": 4}
        evidence = {"settings": [], "loss": [delay, delay], "devices": [
            {"id": "sample", "evidence": "record", "start": "2026-01-01T10:00:00Z", "end": "2026-01-01T10:01:00Z"}]}
        report = summary(graph_data, evidence, self.root, [], [])
        self.assertEqual(report["completed_workflows"], 1)
        self.assertEqual(report["hardware_only_blockers"], ["a"])
        self.assertEqual(report["hardware_verified"], [])
        self.assertEqual(report["median_device_seconds"], 60)
        self.assertEqual(report["recorded_loss_seconds"]["build"], 4)
        self.assertIsNone(report["recorded_loss_seconds"]["duplication"])

    def test_unverified_and_stale_setting_claims(self):
        data = {"tasks": [], "families": {"one": [{"feature": "sample", "protocol": "unknown"}]}}
        setting = {"id": "flow", "feature": "sample", "protocol": "unknown", "evidence": "trial", "family": "one"}
        evidence = {"devices": [], "loss": [], "settings": [setting]}
        for setting["protocol"] in ("unknown", "seen"):
            with self.assertRaises(ValueError):
                summary(data, evidence, None, [], [])
        data["families"]["one"][0]["protocol"] = "seen"
        self.assertEqual(summary(data, evidence, None, [], [])["protocol_settings"], ["flow"])

    def test_generated_overlap_and_failed_build_cleanup(self):
        repo = self.root / "repo"
        repo.mkdir()
        git(repo, "init", "-q", "-b", "base")
        scripts = repo / "tools"
        scripts.mkdir()
        (scripts / "regenerate.py").write_text(
            "from pathlib import Path\nPath('TESTED.md').write_text(Path('one').read_text() + Path('two').read_text())\n")
        (scripts / "check-changed.py").write_text(
            "from pathlib import Path\nassert Path('TESTED.md').read_text() == 'onetwo'\n")
        for name in ["base", "one", "two", "three"]:
            if name != "base":
                git(repo, "switch", "-q", "-c", name, "base")
            (repo / ("one" if name == "three" else name)).write_text(name)
            (repo / "TESTED.md").write_text(name)
            git(repo, "add", ".")
            git(repo, "-c", "user.name=Fixture", "-c", "user.email=test@example.invalid",
                "-c", "commit.gpgsign=false", "commit", "-qm", name)
        refs = ["one", "two", "three"]
        report = plan(repo, "base", refs)
        self.assertEqual(list(report["selected"]), refs[:2])
        self.assertEqual(report["deferred"], {"three": {"one": "one"}})
        reports = self.root / "reports"
        with patch("combine.combine", side_effect=ValueError("build failed")), self.assertRaises(ValueError):
            with redirect_stdout(io.StringIO()):
                run(repo, "base", refs, reports, True)
        receipt, = reports.iterdir()
        self.assertEqual(json.loads(receipt.read_text())["status"], "failed")
        original_run = subprocess.run
        builds = []

        def build(command, **kwargs):
            if command[0] != "tools/dev":
                return original_run(command, **kwargs)
            self.assertEqual((kwargs["cwd"] / "TESTED.md").read_text(), "onetwo")
            builds.append(command)

        with patch("combine.subprocess.run", side_effect=build), redirect_stdout(io.StringIO()):
            run(repo, "base", refs[:2], reports, True)
        self.assertEqual(builds, [["tools/dev", "cargo", "build", "--workspace", "--locked"]])
        self.assertEqual(sorted(json.loads(p.read_text())["status"] for p in reports.iterdir()), ["failed", "passed"])
        self.assertEqual((repo / "TESTED.md").read_text(), "three")
        self.assertEqual(git(repo, "status", "--porcelain"), b"")


if __name__ == "__main__":
    unittest.main()
