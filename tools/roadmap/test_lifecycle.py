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

    def setup_repository(self):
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
        task = sample("input", resource="build")
        tasks = work.index([task])
        persist(root / "backlog.json", {"tasks": [task]})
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
        self.git(tree, "rm", "-q", "outside")
        self.git(tree, "commit", "-qm", "limited")
        head = self.git(tree, "rev-parse", "HEAD")
        with c.locked():
            c.load()
            self.assertEqual(c.preflight("input")["head"], head)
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


if __name__ == "__main__":
    unittest.main()
