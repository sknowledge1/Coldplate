import fcntl
import json
import subprocess
import tempfile
import time
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import patch

import builds
from allocation import scope, work
from campaign import run
from controller import Campaign
from storage import persist, read
from test_campaign import sample

HOUR = 3600


class Builds(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        parent = Path(tmp.name).resolve()
        self.repo = parent / "main"
        (self.repo / "fuzz").mkdir(parents=True)
        self.git(self.repo, "init", "-qb", "main")
        self.git(self.repo, "config", "user.name", "Fixture")
        self.git(self.repo, "config", "user.email", "fixture@example.invalid")
        self.git(self.repo, "config", "core.hooksPath", "/dev/null")
        self.git(self.repo, "config", "commit.gpgsign", "false")
        (self.repo / "input").write_text("source")
        (self.repo / "fuzz/Cargo.toml").write_text("[package]")
        self.git(self.repo, "add", "input", "fuzz")
        self.git(self.repo, "commit", "-qm", "before")
        self.root = self.repo / "internal_use/tools/streams"
        self.root.mkdir(parents=True)
        self.campaign = Campaign(self.root)
        self.outside = parent / "outside"
        self.outside.mkdir()
        (self.outside / "theirs").write_text("keep")
        self.now = int(time.time())

    def git(self, path, *args):
        return subprocess.check_output(["git", *args], cwd=path, text=True, stderr=subprocess.PIPE).strip()

    def checkout(self, name, folder="internal_use/worktrees"):
        tree = self.repo / folder / f"roadmap-{name}"
        self.git(self.repo, "worktree", "add", "-qb", f"roadmap/phase-1-{name}", str(tree), "main")
        for output, artifact in (("target", "debug/deps/libcoldplate.rlib"), ("fuzz/target", "release/parser")):
            (tree / output / artifact).parent.mkdir(parents=True)
            (tree / output / artifact).write_bytes(b"x" * 8192)
            (tree / output / ".rustc_info.json").write_text("{}")
        (tree / "target/debug/.cargo-lock").touch()
        (tree / "notes.log").write_text("evidence")
        return tree

    def job(self, tree, phase="merged", hours=2):
        return dict(phase=phase, path=str(tree), branch=f"roadmap/phase-1-{tree.name[8:]}",
                    updated=self.now - hours * HOUR)

    def release(self, *jobs, **state):
        state = dict(jobs={f"task-{i}": job for i, job in enumerate(jobs)}, **state)
        return builds.release(self.root, state, self.now)

    def built(self, tree):
        return [name for name in builds.OUTPUT if (tree / name).exists()]

    def test_merged_checkout_loses_only_its_build_output(self):
        tree = self.checkout("aa")
        row, = self.release(self.job(tree))
        self.assertEqual((row["result"], row["folders"]), ("removed", ["target", "fuzz/target"]))
        self.assertGreaterEqual(row["bytes"], 16384)
        self.assertEqual(self.built(tree), [])
        self.assertEqual((tree / "input").read_text(), "source")
        self.assertEqual((tree / "fuzz/Cargo.toml").read_text(), "[package]")
        self.assertEqual((tree / "notes.log").read_text(), "evidence")
        self.assertEqual(self.git(tree, "branch", "--show-current"), "roadmap/phase-1-aa")
        logged = json.loads((self.campaign.folder / "builds.log").read_text())
        self.assertEqual((logged["path"], logged["result"]), (str(tree), "removed"))
        self.assertEqual(self.release(self.job(tree)), [])

    def test_preview_lists_sizes_and_removes_nothing(self):
        tree = self.checkout("aa")
        persist(self.campaign.statefile, dict(status="stopped", epoch=1, mode="autonomous", events=[], lease=None,
                                               jobs={"done": self.job(tree)}))
        preview = run(self.campaign, Namespace(action="prune", apply=False))
        self.assertEqual((preview["result"], preview["checkouts"][0]["result"]), ("would remove", "would remove"))
        self.assertGreaterEqual(preview["bytes"], 16384)
        self.assertEqual(preview["size"], "0.0 GiB")
        self.assertEqual(self.built(tree), list(builds.OUTPUT))
        self.assertFalse((self.campaign.folder / "builds.log").exists())
        applied = run(self.campaign, Namespace(action="prune", apply=True))
        self.assertEqual((applied["bytes"], applied["checkouts"][0]["result"]), (preview["bytes"], "removed"))
        self.assertEqual(self.built(tree), [])

    def test_open_and_recently_closed_work_keeps_its_build(self):
        fresh, blocked, working, resumed, replaced = map(self.checkout, ("aa", "bb", "cc", "dd", "ee"))
        state = dict(
            jobs={"fresh": self.job(fresh, hours=0), "blocked": self.job(blocked, "blocked"),
                  "working": self.job(working, "working", 90)},
            waiting={"resumed": self.job(resumed, "working", 90)},
            archive=[dict(self.job(resumed, "blocked", 90), task="resumed"),
                     dict(self.job(replaced, "working", 3), task="replaced")])
        rows = builds.sweep(self.root, state, self.now, True)
        self.assertEqual({Path(row["path"]).name: row["result"] for row in rows},
                         {"roadmap-aa": "kept", "roadmap-bb": "kept", "roadmap-ee": "kept"})
        self.assertTrue(all(row["wait"] > 0 for row in rows))
        self.assertEqual(builds.release(self.root, state, self.now), [])
        later = builds.release(self.root, state, self.now + 23 * HOUR)
        self.assertEqual({Path(row["path"]).name: row["phase"] for row in later},
                         {"roadmap-aa": "merged", "roadmap-bb": "blocked", "roadmap-ee": "replaced"})
        for tree in (working, resumed):
            self.assertEqual(self.built(tree), list(builds.OUTPUT))
        for tree in (fresh, blocked, replaced):
            self.assertEqual(self.built(tree), [])

    def test_a_link_never_leads_removal_out_of_the_checkout(self):
        linked, inner = self.checkout("aa"), self.checkout("bb")
        (linked / "target").rename(linked / "moved")
        (linked / "target").symlink_to(self.outside)
        (inner / "target/debug/shared").symlink_to(self.outside)
        rows = {Path(row["path"]).name: row for row in self.release(self.job(linked), self.job(inner))}
        self.assertEqual(rows["roadmap-aa"]["result"], "kept")
        self.assertIn("link", rows["roadmap-aa"]["reason"])
        self.assertEqual(self.built(linked), list(builds.OUTPUT))
        self.assertEqual(rows["roadmap-bb"]["result"], "removed")
        self.assertEqual((self.outside / "theirs").read_text(), "keep")

    def test_a_checkout_in_doubt_keeps_its_build(self):
        moved = self.checkout("aa")
        self.git(moved, "switch", "-qc", "other")
        elsewhere = self.checkout("bb", folder="elsewhere")
        plain = self.checkout("cc")
        (plain / "target/.rustc_info.json").unlink()
        tracked = self.checkout("dd")
        self.git(tracked, "add", "-f", "target/debug/deps/libcoldplate.rlib")
        undated = self.checkout("ee")
        jobs = [self.job(tree) for tree in (moved, elsewhere, plain, tracked, undated)]
        del jobs[-1]["updated"]
        rows = self.release(*jobs)
        self.assertEqual([row["result"] for row in rows], ["kept"] * 5)
        reasons = " ".join(row["reason"] for row in rows)
        for reason in ("branch", "managed", "Cargo output", "tracked", "closing time"):
            self.assertIn(reason, reasons)
        for tree in (moved, elsewhere, plain, tracked, undated):
            self.assertEqual(self.built(tree), list(builds.OUTPUT))
        lines = (self.campaign.folder / "builds.log").read_text().splitlines()
        self.release(*jobs)
        self.assertEqual((self.campaign.folder / "builds.log").read_text().splitlines(), lines)

    def test_a_running_build_or_program_keeps_the_output(self):
        locked, running = self.checkout("aa"), self.checkout("bb")
        with (locked / "target/debug/.cargo-lock").open() as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            child = subprocess.Popen(["sleep", "60"], cwd=running / "target/debug")
            try:
                rows = self.release(self.job(locked), self.job(running))
            finally:
                child.kill()
                child.wait()
        self.assertEqual([row["result"] for row in rows], ["kept", "kept"])
        self.assertIn("lock", rows[0]["reason"])
        self.assertIn("process", rows[1]["reason"])
        self.assertEqual([row["result"] for row in self.release(self.job(locked), self.job(running))],
                         ["removed", "removed"])

    def test_owner_hold_stops_removal_until_lifted(self):
        tree = self.checkout("aa")
        hold = self.campaign.folder / builds.HOLD
        hold.touch()
        row, = self.release(self.job(tree))
        self.assertEqual((row["result"], row["reason"]), ("kept", "NO_CLEANUP hold"))
        self.assertTrue(builds.report(self.root, dict(jobs={"done": self.job(tree)}), self.now, False)["hold"])
        self.assertEqual(self.built(tree), list(builds.OUTPUT))
        hold.unlink()
        self.assertEqual(self.release(self.job(tree))[0]["result"], "removed")

    def test_a_new_cycle_and_a_closed_assignment_clear_finished_work(self):
        first, second = self.checkout("aa"), self.checkout("bb")
        task = sample("one")
        tasks = work.index([task])
        persist(self.root / "backlog.json", {"tasks": [task]})
        persist(self.campaign.folder / "scope.json", scope(tasks))
        persist(self.campaign.queuefile, work.schedule(tasks, {}, 1))
        self.campaign.control("start", self.now)
        state = read(self.campaign.statefile)
        state["jobs"]["earlier"] = self.job(first)
        persist(self.campaign.statefile, state)
        with patch("campaign.activation"), patch("report.refresh"):
            cycle = run(self.campaign, Namespace(action="begin"))
        self.assertEqual([(row["path"], row["result"]) for row in cycle["builds"]], [(str(first), "removed")])
        self.assertEqual(self.built(first), [])
        with patch("controller.shutil.disk_usage", return_value=Namespace(free=1 << 39)), self.campaign.locked():
            self.campaign.load()
            self.campaign.dispatch(self.now, 0)
            self.campaign.state["jobs"]["later"] = self.job(second)
            self.campaign.commit()
        with patch("report.refresh"):
            result = run(self.campaign, Namespace(action="block", token=cycle["token"], task="one",
                                                  note="Waiting for a device report"))
        self.assertEqual(result["phase"], "blocked")
        self.assertEqual([(row["path"], row["result"]) for row in result["builds"]], [(str(second), "removed")])
        self.assertEqual(self.built(second), [])
        self.assertNotIn("builds", read(self.campaign.statefile)["jobs"]["one"])

if __name__ == "__main__":
    unittest.main()
