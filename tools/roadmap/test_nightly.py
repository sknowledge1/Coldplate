import fcntl
import json
import os
import sys
import tempfile
import time
import unittest
from datetime import date, timedelta
from pathlib import Path
from unittest.mock import patch

import nightly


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
        self.control()

    def control(self, **kwargs):
        state = {"epoch": 1, "status": "running", **kwargs}
        nightly.persist(self.folder / "state.json", state)

    def trial(self, script, minutes=1):
        steps = {"workflows": [sys.executable, "-c", script], "visual": [sys.executable, "-c", "pass"]}
        with (patch.object(nightly, "checkout", return_value=(self.tree, "tree")),
              patch.object(nightly, "free_space"), patch.object(nightly, "plan", return_value=steps)):
            return nightly.run(self.root, self.day, minutes, True)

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
            plans = [nightly.run(self.root, self.day + timedelta(days=i), 45, False)["plan"] for i in range(5)]
            self.assertEqual(len({p["fuzz"][-1] for p in plans}), 5)
            for plan in plans:
                self.assertNotIn("physical", plan["workflows"])
                self.assertIn("both", plan["workflows"])
                self.assertIn("faults", plan["workflows"])
                self.assertIn("--base", plan["visual"])
            tools.return_value = None
            with self.assertRaisesRegex(ValueError, "bwrap"):
                nightly.run(self.root, self.day, 45, False)
            child.assert_not_called()
            self.assertFalse(self.receipt.exists())

    def test_refuse_overlapping_and_suspended_runs(self):
        self.control(status="paused")
        with self.assertRaisesRegex(ValueError, "paused"):
            self.trial("pass")
        self.control(lease={"until": time.time() + 500})
        with self.assertRaisesRegex(ValueError, "cycle active"):
            self.trial("pass")
        self.control()
        with (self.receipt.parent / "nightly.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            with self.assertRaises(BlockingIOError):
                self.trial("pass")
        self.assertFalse(self.receipt.exists())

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
        result = nightly.run(self.root, self.day, 45, True)
        self.assertEqual(result["status"], "blocked")
        self.assertEqual(result["steps"], {})

    def test_failed_workflow_stops_before_using_stale_binaries(self):
        result = self.trial("raise SystemExit(1)")
        self.assertEqual(result["status"], "failed")
        self.assertNotIn("visual", result["steps"])

    def test_timeout_terminates_child(self):
        result = self.trial("import os, time\nprint(os.getpid(), flush=True)\ntime.sleep(30)", minutes=0.015)
        self.assertEqual(result["status"], "timeout")
        pid = int(Path(result["steps"]["workflows"]["log"]).read_text())
        with self.assertRaises(ProcessLookupError):
            os.kill(pid, 0)

    def test_interrupts_and_redirects(self):
        result = self.trial(f"import pathlib, time\npathlib.Path({str(self.folder / 'STOP')!r}).touch()\ntime.sleep(30)")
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
