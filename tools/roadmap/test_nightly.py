import fcntl
import json
import os
import sys
import tempfile
import time
import unittest
from datetime import date, datetime, timedelta, timezone
from pathlib import Path
from unittest.mock import Mock, patch

import nightly
from controller import Campaign


class Nightly(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name).resolve()
        self.folder = self.root / "tools/streams/campaign"
        self.folder.mkdir(parents=True)
        self.tree = self.root / "worktrees/roadmap-nightly"
        self.tree.mkdir(parents=True)
        self.day = date(2026, 1, 1)
        self.receipt = self.folder / "nightly/2026-01-01.json"
        self.now = datetime(2026, 1, 1, tzinfo=timezone.utc).timestamp()
        refresh = patch.object(nightly.dashboard, "refresh")
        self.refresh = refresh.start()
        self.addCleanup(refresh.stop)
        self.control()

    def control(self, **kwargs):
        state = {"epoch": 1, "status": "running", "lease": None, "mode": "autonomous",
                 "jobs": {}, "events": [], **kwargs}
        nightly.persist(self.folder / "state.json", state)

    def trial(self, script):
        steps = {"workflows": [sys.executable, "-c", script], "visual": [sys.executable, "-c", "pass"]}
        with (patch.object(nightly, "checkout", return_value=(self.tree, "tree")),
              patch.object(nightly, "free_space"), patch.object(nightly, "plan", return_value=steps)):
            return nightly.run(self.root, self.day, True)

    def test_preview_and_rotation(self):
        for source in ("tests/customer_uses/verify.py", "tests/verification/visual/approved/fans-light.png",
                       "worktrees/roadmap-nightly/tools/dev", "worktrees/roadmap-nightly/tools/verify/fuzz.py",
                       "worktrees/roadmap-nightly/tools/verify/visual.py"):
            path = self.root / source
            path.parent.mkdir(parents=True, exist_ok=True)
            path.touch()
        (self.root / "locks").mkdir()
        with patch.object(nightly, "checkout", return_value=(self.tree, "head")), patch("shutil.which") as tools, \
                patch("shutil.disk_usage") as disk, patch("subprocess.Popen") as child:
            disk.return_value.free = 100 * 1024**3
            plans = [nightly.run(self.root, self.day + timedelta(days=i), False)["plan"] for i in range(5)]
            self.assertEqual(len({p["fuzz"][-1] for p in plans}), 5)
            for plan in plans:
                self.assertNotIn("physical", plan["workflows"])
                self.assertIn("both", plan["workflows"])
                self.assertIn("faults", plan["workflows"])
                self.assertIn("--base", plan["visual"])
                self.assertIn("--with-german", plan["visual"])
                self.assertTrue(plan["visual"][-1].endswith("/visual/review"))
            tools.return_value = None
            with self.assertRaisesRegex(ValueError, "bwrap"):
                nightly.run(self.root, self.day, False)
            child.assert_not_called()
            self.assertFalse(self.receipt.exists())

    def test_visual_review_uses_the_checked_revision_and_run_directory(self):
        output = self.receipt.with_suffix("")
        folder = output / "visual"
        (folder / "review").mkdir(parents=True)
        frames = {"fans-dark": {"issues": ["unexpected pixels or colours"]}}
        nightly.persist(folder / "review/review.json", frames)
        head = "a" * 40
        shots = Mock()
        shots.inspect_visual.side_effect = lambda base, run, rows, sha: nightly.persist(
            run / "inspection.json", dict(head=sha, frames=rows, reviewed={}))
        with patch.dict(sys.modules, shots=shots):
            nightly.record_visual(self.root, output, head)
        shots.inspect_visual.assert_called_once_with(self.root / "tests/verification/visual/approved",
                                                     folder, frames, head)
        self.assertEqual(nightly.read(output / "result.json")["source"]["head"], head)
        self.assertEqual(nightly.read(folder / "inspection.json")["head"], head)

    def test_refuse_overlapping_and_suspended_runs(self):
        self.control(status="paused")
        with self.assertRaisesRegex(ValueError, "paused"):
            self.trial("pass")
        self.control()
        with (self.receipt.parent / "nightly.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            with self.assertRaises(BlockingIOError):
                self.trial("pass")
        self.assertFalse(self.receipt.exists())

    def test_active_development_queues_until_checkpoint(self):
        self.control(lease={"until": time.time() + 500})
        request = self.receipt.parent / "request.json"
        with patch("subprocess.Popen") as child:
            result = self.trial("pass")
            self.assertEqual(result, dict(status="queued", day="2026-01-01", epoch=1))
            self.assertEqual(nightly.read(request), result)
            self.assertTrue(nightly.pending(self.folder, self.now))
            self.assertFalse(nightly.pending(self.folder, self.now + 86400))
            self.assertFalse(self.receipt.exists())
            self.refresh.assert_called_once_with(self.folder.parent)
            child.assert_not_called()
        self.control()
        self.assertTrue(nightly.pending(self.folder, self.now))
        campaign = Campaign(self.folder.parent)
        with campaign.locked(), self.assertRaisesRegex(ValueError, "overnight verification queued"):
            campaign.begin(self.now)
        self.assertEqual(self.trial("pass")["status"], "passed")
        with campaign.locked():
            self.assertIn("token", campaign.begin(self.now))
        self.assertFalse(request.exists())
        self.assertFalse(nightly.pending(self.folder, self.now))
        self.control(lease={"until": time.time() + 500})
        with self.assertRaisesRegex(ValueError, "already attempted"):
            self.trial("pass")
        self.assertFalse(request.exists())

    def test_a_live_worker_queues_the_run_until_it_expires(self):
        job = dict(phase="working", owner="worker-a")
        for until, status in ((time.time() + 500, "queued"), (time.time() - 1, "passed")):
            self.control(jobs={"task": job}, workers={"worker-a": dict(token="t", until=until)})
            self.assertEqual(self.trial("pass")["status"], status)

    def test_queue_honours_stop_and_redirect(self):
        self.control(lease={"until": time.time() + 500})
        self.trial("pass")
        (self.folder / "STOP").touch()
        self.assertFalse(nightly.pending(self.folder, self.now))
        (self.folder / "STOP").unlink()
        self.control(epoch=2)
        self.assertFalse(nightly.pending(self.folder, self.now))

    def test_pass_and_never_repeat(self):
        result = self.trial("import os\nassert os.environ['CARGO_NET_OFFLINE'] == 'true'\n"
                            "assert os.environ['COLDPLATE_CARGO_MAX_SLOTS'] == '1'")
        self.assertEqual(result["status"], "passed")
        self.assertEqual(result, json.loads(self.receipt.read_text()))
        with self.assertRaisesRegex(ValueError, "already attempted"):
            self.trial("pass")

    def test_lost_runner_receipt_is_retained(self):
        self.receipt.parent.mkdir()
        nightly.persist(self.receipt, {"status": "running", "head": "previous"})
        with self.assertRaisesRegex(ValueError, "already attempted"):
            self.trial("pass")
        prior = nightly.read(self.receipt)
        self.assertEqual(prior["head"], "previous")
        self.assertEqual(prior["status"], "interrupted")

    def test_checked_out_revision_must_remain_clean(self):
        result = nightly.run(self.root, self.day, True)
        self.assertEqual(result["status"], "blocked")
        self.assertEqual(result["steps"], {})

    def test_failed_workflow_stops_before_using_stale_binaries(self):
        result = self.trial("raise SystemExit(1)")
        self.assertEqual(result["status"], "failed")
        self.assertNotIn("visual", result["steps"])

    def test_long_run_refreshes_without_cutoff(self):
        reports = []

        def capture(root):
            with (root / "backlog.queue.lock").open("a") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                reports.append(nightly.read(self.receipt))

        self.refresh.side_effect = capture
        with patch.object(nightly, "time", wraps=time) as clock:
            clock.monotonic.side_effect = range(0, 86400, 3600)
            result = self.trial("pass")
        self.assertEqual(result["status"], "passed")
        self.assertGreater(result["seconds"], 3600)
        self.assertEqual([list(r["steps"]) for r in reports], [
            [], ["workflows"], ["workflows", "visual"], ["workflows", "visual"]])
        self.assertEqual(reports[-1], result)

    def test_interrupts_and_redirects(self):
        result = self.trial("import os, pathlib, time\nprint(os.getpid(), flush=True)\n"
                            f"pathlib.Path({str(self.folder / 'STOP')!r}).touch()\ntime.sleep(30)")
        pid = int(Path(result["steps"]["workflows"]["log"]).read_text())
        with self.assertRaises(ProcessLookupError):
            os.kill(pid, 0)
        self.assertEqual(result["status"], "blocked")
        self.assertNotIn("visual", result["steps"])
        self.assertIn("stopped", result["reason"])
        (self.folder / "STOP").unlink()
        self.day += timedelta(days=1)
        script = f"import pathlib\npathlib.Path({str(self.folder / 'state.json')!r}).write_text("
        result = self.trial(script + """'{"status":"running","epoch":2}')""")
        self.assertIn("campaign changed", result["reason"])

    def test_checkout_restrictions(self):
        current = {"--git-common-dir": str(self.root.parent / ".git"), "--show-toplevel": str(self.tree),
                   "HEAD": "current", "refs/remotes/origin/main": "current", "--show-current": "",
                   "--absolute-git-dir": str(self.tree), "--porcelain": ""}
        with patch.object(nightly, "git", side_effect=lambda tree, *args: current[args[-1]]):
            self.assertEqual(nightly.checkout(self.root), (self.tree, "current"))
            for name in ("--show-current", "HEAD", "--porcelain", "--show-toplevel", "--git-common-dir"):
                with patch.dict(current, {name: "moved"}), self.assertRaises(ValueError):
                    nightly.checkout(self.root)


if __name__ == "__main__":
    unittest.main()
