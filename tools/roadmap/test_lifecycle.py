import subprocess
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from allocation import scope, work
from controller import Campaign
from storage import persist, read
from test_campaign import sample


class Lifecycle(unittest.TestCase):
    def git(self, path, *args):
        return subprocess.check_output(["git", *args], cwd=path, text=True, stderr=subprocess.PIPE).strip()

    def setup_repository(self, *rows):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        parent = Path(tmp.name).resolve()
        repo = parent / "main"
        repo.mkdir()
        self.git(repo, "init", "-qb", "main")
        self.git(repo, "config", "user.name", "Fixture")
        self.git(repo, "config", "user.email", "fixture@example.invalid")
        self.git(repo, "config", "core.hooksPath", "/dev/null")
        self.git(repo, "config", "commit.gpgsign", "false")
        (repo / "input").write_text("original")
        self.git(repo, "add", "input")
        self.git(repo, "commit", "-qm", "before")
        base = self.git(repo, "rev-parse", "HEAD")
        self.git(repo, "update-ref", "refs/remotes/origin/main", base)
        root = repo / "internal_use/tools/streams"
        root.mkdir(parents=True)
        campaign = Campaign(root)
        rows = rows or [sample("input", resource="build")]
        tasks = work.index(rows)
        persist(root / "backlog.json", {"tasks": list(rows)})
        persist(campaign.queuefile, work.schedule(tasks, {}, 1))
        persist(campaign.folder / "scope.json", scope(tasks))
        campaign.control("start", 10)
        return repo, base, campaign

    @patch("controller.shutil.disk_usage", return_value=SimpleNamespace(free=1 << 39))
    def test_verified_squash(self, usage):
        repo, base, c = self.setup_repository()
        tree = repo.parent / "worker"
        with c.locked():
            c.begin(12)
            c.load()
            job = c.dispatch(13, 1)["input"]
            c.commit()
        branch = job["branch"]
        self.git(repo, "worktree", "add", "-qb", branch, str(tree), "main")
        with c.locked():
            c.load()
            c.change("input", "bind", 14, path=str(tree))
            c.commit()
        (tree / "input").write_text("after")
        (tree / "outside").write_text("other")
        self.git(tree, "add", ".")
        self.git(tree, "commit", "-qm", "combined")
        with c.locked():
            c.load()
            with self.assertRaisesRegex(ValueError, "reserve"):
                c.preflight("input")
            c.amend("input", job["owner"], "outside", "Add the second fixture", 14)
            c.commit()
        with c.locked():
            c.load()
            self.assertEqual(c.preflight("input")["head"], self.git(tree, "rev-parse", "HEAD"))
        self.git(tree, "rm", "-q", "outside")
        self.git(tree, "commit", "-qm", "limited")
        head = self.git(tree, "rev-parse", "HEAD")
        with c.locked():
            c.load()
            self.assertEqual(c.preflight("input")["head"], head)
            self.assertEqual(c.inspect(15)["input"]["preflight"], dict(head=head, base=base, branch=branch))
            c.change("input", "publish", 15, pr=1)
            c.commit()
        receipt = c.root.parent / "integration/checked-1.json"
        receipt.parent.mkdir()
        verification = dict(number=1, branch=branch, base=base, head=head)
        persist(receipt, verification)
        with c.locked():
            c.load()
            c.change("input", "review", 16, reviewer="independent", note="Checked the changed input")
            c.commit()
        pr = dict(host="github.com", repository="sknowledge1/Coldplate", number=1,
                  headBranch=branch, baseBranch="main", headSha=head, behindBy=0,
                  state="open", isDraft=False, mergeability="mergeable", unresolvedThreads=0,
                  checks=dict(pending=0, passed=1, failed=[]),
                  checkRuns=[dict(name="Check", status="success", required=True)])
        with c.locked():
            c.load()
            persist(receipt, dict(verification, head=base))
            with self.assertRaises(ValueError):
                c.handoff("input", pr)
            persist(receipt, verification)
            self.assertEqual(c.handoff("input", pr)["expectedHeadSha"], head)
        with c.locked():
            c.load()
            c.lend("input", 16)
            c.commit()
        self.assertEqual(list(read(c.statefile)["workers"]), [job["owner"]])
        self.git(repo, "merge", "--squash", "-q", head)
        self.git(repo, "commit", "-qm", "Approved (#1)")
        merged = self.git(repo, "rev-parse", "HEAD")
        self.git(repo, "update-ref", "refs/remotes/origin/main", merged)
        with c.locked():
            c.load()
            c.change("input", "merged", 17, sha=merged)
            c.commit()
        self.assertFalse(read(c.queuefile)["claims"])
        self.assertEqual(read(c.statefile)["jobs"]["input"]["merged"], merged)
        self.assertEqual(read(c.statefile)["workers"], {})

    @patch("controller.shutil.disk_usage", return_value=SimpleNamespace(free=1 << 39))
    def test_private_work_closes_without_a_pull_request(self, usage):
        repo, _, c = self.setup_repository()
        tree = repo.parent / "worker"
        closing = dict(reviewer="reviewer", note="Private harness works")
        with c.locked():
            c.begin(12)
            c.load()
            job = c.dispatch(13, 1)["input"]
            self.git(repo, "worktree", "add", "-qb", job["branch"], str(tree), "main")
            c.change("input", "bind", 14, path=str(tree))
            (c.root / "submissions").mkdir()
            persist(c.root / "submissions/input.json", dict(task="input", title="input", owner=job["owner"],
                                                            source="internal_use/tests", observation="Harness runs"))
            (tree / "input").write_text("after")
            with self.assertRaisesRegex(ValueError, "checkout's changes"):
                c.change("input", "observe", 15, **closing)
            self.git(tree, "commit", "-qam", "unpublished")
            with self.assertRaisesRegex(ValueError, "checkout's changes"):
                c.change("input", "observe", 16, **closing)
            self.git(tree, "switch", "-q", "--detach", "main")
            with self.assertRaisesRegex(ValueError, "its own branch"):
                c.change("input", "observe", 16, **closing)
            self.git(tree, "switch", "-q", job["branch"])
            self.git(tree, "reset", "-q", "--hard", "main")
            c.state["jobs"]["input"]["pr"] = 42
            with self.assertRaisesRegex(ValueError, "published"):
                c.change("input", "observe", 17, **closing)
            del c.state["jobs"]["input"]["pr"]
            self.assertEqual(c.change("input", "observe", 18, **closing)["phase"], "observed")
            self.assertNotIn("input", c.queue["claims"])

    @patch("controller.shutil.disk_usage", return_value=SimpleNamespace(free=1 << 39))
    def test_a_bundle_merges_every_member_in_one_squash(self, usage):
        rows = [sample("input", resource="build", paths=["input"]),
                sample("second", resource="build", paths=["input", "second"], requires=["input"])]
        repo, base, c = self.setup_repository(*rows)
        tree = repo.parent / "worker"
        with c.locked():
            c.begin(12)
            c.load()
            jobs = c.dispatch(13, 1)
            c.commit()
        self.assertEqual(set(jobs), {"input", "second"})
        branch = jobs["input"]["branch"]
        self.git(repo, "worktree", "add", "-qb", branch, str(tree), "main")
        with c.locked():
            c.load()
            c.change("second", "bind", 14, path=str(tree))
            c.commit()
        (tree / "input").write_text("after")
        (tree / "second").write_text("added")
        self.git(tree, "add", ".")
        self.git(tree, "commit", "-qm", "both")
        head = self.git(tree, "rev-parse", "HEAD")
        with c.locked():
            c.load()
            c.change("input", "publish", 15, pr=3)
            c.commit()
        receipt = c.root.parent / "integration/checked-3.json"
        receipt.parent.mkdir()
        persist(receipt, dict(number=3, branch=branch, base=base, head=head))
        with c.locked():
            c.load()
            c.change("second", "review", 16, reviewer="independent", note="Checked both")
            c.commit()
        self.git(repo, "merge", "--squash", "-q", head)
        self.git(repo, "commit", "-qm", "Both (#3)")
        merged = self.git(repo, "rev-parse", "HEAD")
        self.git(repo, "update-ref", "refs/remotes/origin/main", merged)
        with c.locked():
            c.load()
            c.change("input", "merged", 17, sha=merged)
            c.commit()
        state = read(c.statefile)
        for key in ("input", "second"):
            self.assertEqual((state["jobs"][key]["phase"], state["jobs"][key]["pr"], state["jobs"][key]["merged"]),
                             ("merged", 3, merged))
        self.assertFalse(read(c.queuefile)["claims"])
        self.assertEqual([e["task"] for e in state["events"] if e["event"] == "merged"], ["input", "second"])


    @patch("controller.shutil.disk_usage", return_value=SimpleNamespace(free=1 << 39))
    def test_a_member_that_leaves_takes_the_review_with_it(self, usage):
        rows = [sample("d1", resource="build", paths=["input"]),
                sample("d2", resource="build", paths=["input", "second"])]
        repo, base, c = self.setup_repository(*rows)
        tree = repo.parent / "worker"
        with c.locked():
            c.begin(12)
            c.load()
            branch = c.dispatch(13, 1)["d1"]["branch"]
            c.commit()
        self.git(repo, "worktree", "add", "-qb", branch, str(tree), "main")
        receipt = c.root.parent / "integration/checked-42.json"
        receipt.parent.mkdir()

        def submit(message, at):
            self.git(tree, "add", "-A")
            self.git(tree, "commit", "-qm", message)
            head = self.git(tree, "rev-parse", "HEAD")
            with c.locked():
                c.load()
                c.change("d1", "publish", at, pr=42)
                c.commit()
            persist(receipt, dict(number=42, branch=branch, base=base, head=head))
            with c.locked():
                c.load()
                c.change("d1", "review", at + 1, reviewer="independent", note="Checked " + message)
                c.commit()
            return head

        with c.locked():
            c.load()
            c.change("d1", "bind", 14, path=str(tree))
            c.commit()
        (tree / "input").write_text("after")
        (tree / "second").write_text("added")
        submit("both", 15)
        with c.locked():
            c.load()
            c.change("d2", "block", 17, note="Needs a device")
            c.commit()
        job = read(c.statefile)["jobs"]["d1"]
        self.assertEqual((job["phase"], job["pr"]), ("published", 42))
        self.assertFalse({"review", "receipt"} & set(job))
        self.assertEqual(job["bundle"], ["d1"])
        with c.locked():
            c.load()
            with self.assertRaisesRegex(ValueError, "review"):
                c.handoff("d1", {})
            with self.assertRaisesRegex(ValueError, "review"):
                c.change("d1", "merged", 18, sha=base)
        (tree / "second").unlink()
        head = submit("d1 alone", 19)
        pr = dict(host="github.com", repository="sknowledge1/Coldplate", number=42,
                  headBranch=branch, baseBranch="main", headSha=head, behindBy=0,
                  state="open", isDraft=False, mergeability="mergeable", unresolvedThreads=0,
                  checks=dict(pending=0, passed=1, failed=[]),
                  checkRuns=[dict(name="Check", status="success", required=True)])
        with c.locked():
            c.load()
            self.assertEqual(c.handoff("d1", pr)["expectedHeadSha"], head)

if __name__ == "__main__":
    unittest.main()
