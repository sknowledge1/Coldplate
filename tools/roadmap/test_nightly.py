import fcntl
import hashlib
import json
import os
import subprocess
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

    def trial(self, script, **later):
        with patch.object(nightly, "checkout", return_value=(self.tree, "tree")):
            return self.night(script, **later)

    def night(self, script, **later):
        steps = {name: [sys.executable, "-c", code] for name, code in
                 {"workflows": script, "visual": "pass", **later}.items()}
        with patch.object(nightly, "free_space"), patch.object(nightly, "plan", return_value=steps):
            return nightly.run(self.root, self.day, True)

    def linked(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        main = Path(directory.name).resolve()

        def git(*args):
            return subprocess.check_output(["git", "-c", "user.name=a", "-c", "user.email=a@example.com", *args],
                                           cwd=main, text=True, stderr=subprocess.DEVNULL).strip()

        git("init", "-q")
        blank = git("write-tree")
        first = git("commit-tree", blank, "-m", "first")
        newer = git("commit-tree", blank, "-p", first, "-m", "newer")
        git("update-ref", "refs/remotes/origin/main", first)
        self.root = main / "internal_use"
        self.folder = self.root / "tools/streams/campaign"
        self.folder.mkdir(parents=True)
        self.tree = self.root / "worktrees/roadmap-nightly"
        git("worktree", "add", "-q", "--detach", str(self.tree), first)
        self.receipt = self.folder / "nightly/2026-01-01.json"
        self.control()
        return first, newer

    def verifier(self, code=1, head="tree", build="passed", window=b"window"):
        run = self.root / "tests/customer_uses/results/verify/review-1"
        run.mkdir(parents=True, exist_ok=True)
        binary = self.tree / "target/debug/coldplate"
        binary.parent.mkdir(parents=True, exist_ok=True)
        binary.write_bytes(b"window")
        nightly.persist(run / "result.json", dict(
            source=dict(head=head), binaries=dict(coldplate=hashlib.sha256(window).hexdigest()),
            outcomes=[dict(id="build", status=build), dict(id="gpu", status="failed")]))
        return f"print({str(run)!r})\nraise SystemExit({code})"

    def pictures(self):
        review = self.receipt.with_suffix("") / "visual/review/review.json"
        return f"import pathlib\np = pathlib.Path({str(review)!r})\np.parent.mkdir(parents=True)\np.write_text('{{}}')"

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
                self.assertEqual(plan["workflows"][plan["workflows"].index("--against") + 1], "HEAD")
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

    def test_an_inspection_without_eligible_frames_is_recorded(self):
        output = self.receipt.with_suffix("")
        (output / "visual/review").mkdir(parents=True)
        nightly.persist(output / "visual/review/review.json",
                        {"sensors-light": {"issues": ["unexpected pixels or colours"]}})
        with patch.dict(sys.modules, shots=Mock()):
            nightly.record_visual(self.root, output, "a" * 40)
        self.assertEqual(nightly.read(output / "visual/inspection.json"),
                         dict(head="a" * 40, frames={}, reviewed={}))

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

    def test_failed_workflow_never_uses_stale_binaries(self):
        run = self.root / "tests/customer_uses/results/verify/review-1"
        for case, code, reason in (
                (dict(), 1, "no run folder"), (dict(head="older"), 1, "another revision"),
                (dict(build="failed"), 1, "build did not pass"), (dict(window=b"other"), 1, "built again"),
                (dict(build="blocked"), 2, "build did not pass"), ("missing", 1, "No such file"),
                ("damaged", 1, "Expecting value"), ("[]", 1, "list indices")):
            with self.subTest(case=case, code=code):
                script = self.verifier(code, **case) if isinstance(case, dict) else self.verifier(code)
                if case == {}:
                    script = "raise SystemExit(1)"
                elif case == "missing":
                    (run / "result.json").unlink()
                elif isinstance(case, str):
                    (run / "result.json").write_text(case)
                result = self.trial(script, visual="raise SystemExit('stale')", fuzz="pass")
                self.assertEqual(result["status"], "failed" if code == 1 else "blocked")
                self.assertEqual(result["steps"]["visual"]["status"], "skipped")
                self.assertIn(reason, result["steps"]["visual"]["reason"])
                self.assertEqual(result["steps"]["fuzz"]["status"], "passed")
            self.day += timedelta(days=1)

    def test_failed_workflow_with_a_proven_build_keeps_the_later_steps(self):
        result = self.trial(self.verifier(), fuzz="pass")
        self.assertEqual({name: step["status"] for name, step in result["steps"].items()},
                         dict(workflows="failed", visual="passed", fuzz="passed"))
        self.assertEqual(result["status"], "failed")

    def test_a_failed_picture_record_blocks_only_its_step(self):
        with patch.object(nightly, "record_visual", side_effect=ModuleNotFoundError("No module named 'parity.core'")):
            result = self.trial("pass", visual=self.pictures(), fuzz="pass")
        self.assertEqual(result["status"], "blocked")
        self.assertEqual(result["steps"]["visual"]["status"], "blocked")
        self.assertIn("parity.core", result["steps"]["visual"]["reason"])
        self.assertEqual(result["steps"]["fuzz"]["status"], "passed")

    def test_stops_still_end_the_night(self):
        def paused(*args):
            self.control(status="paused")
            raise OSError("disk")

        for effect, reason in ((KeyboardInterrupt, "interrupted"), (paused, "paused")):
            with self.subTest(reason=reason), patch.object(nightly, "record_visual", side_effect=effect):
                result = self.trial("pass", visual=self.pictures(), fuzz="pass")
                self.assertEqual(result["status"], "blocked")
                self.assertIn(reason, result["reason"])
                self.assertEqual(result["steps"]["visual"]["status"], "blocked")
                self.assertNotEqual(result["steps"].get("fuzz", {}).get("status"), "passed")
            self.control()
            self.day += timedelta(days=1)
            self.receipt = self.receipt.with_name(f"{self.day}.json")
        stop = f"import pathlib\npathlib.Path({str(self.folder / 'STOP')!r}).touch()\n"
        result = self.trial(stop + self.verifier(), fuzz="pass")
        self.assertEqual(result["status"], "blocked")
        self.assertIn("stopped", result["reason"])
        self.assertEqual(list(result["steps"]), ["workflows"])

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

    def test_main_can_move_during_the_night(self):
        first, newer = self.linked()
        fetched = f"import subprocess\nsubprocess.check_call(['git', 'update-ref', 'refs/remotes/origin/main', {newer!r}])"
        with patch.dict(sys.modules, shots=Mock()):
            result = self.night(fetched, visual=self.pictures(), fuzz="pass")
        self.assertEqual({name: step["status"] for name, step in result["steps"].items()},
                         dict(workflows="passed", visual="passed", fuzz="passed"), result.get("reason"))
        self.assertEqual((result["status"], result["head"]), ("passed", first))
        with self.assertRaisesRegex(ValueError, "update nightly checkout to origin/main"):
            nightly.run(self.root, self.day, False)

    def test_a_changed_checkout_ends_the_night(self):
        for change, reason in (("git switch -q --detach origin/main", "revision changed"),
                               ("touch stray", "dirty"), ("git switch -q -c other", "detach"),
                               ("touch $(git rev-parse --absolute-git-dir)/MERGE_HEAD", "unfinished")):
            with self.subTest(change=change):
                _, newer = self.linked()
                move = f"git update-ref refs/remotes/origin/main {newer} && {change}"
                result = self.night(f"import subprocess\nsubprocess.check_call({move!r}, shell=True)", fuzz="pass")
                self.assertEqual(result["status"], "blocked")
                self.assertIn(reason, result["reason"])
                self.assertEqual(list(result["steps"]), ["workflows"])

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
