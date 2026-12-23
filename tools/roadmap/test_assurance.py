import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from assurance import MAIN, inspect_checkout, merge_ready, merged, review, revision


class Gates(unittest.TestCase):
    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.path, text=True).strip()

    def commit(self, value, title):
        (self.path / "input").write_text(value)
        self.git("add", "input")
        self.git("commit", "-qm", title)
        return self.git("rev-parse", "HEAD")

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name)
        self.git("init", "-qb", "main")
        self.git("config", "user.name", "Fixture")
        self.git("config", "user.email", "test@example.invalid")
        self.git("config", "core.hooksPath", "/dev/null")
        self.git("config", "commit.gpgsign", "false")
        self.base = self.commit("before", "Base")
        self.git("update-ref", MAIN, self.base)
        self.git("switch", "-qc", "feature")
        self.head = self.commit("after", "Feature")
        self.job = dict(owner="first", path=str(self.path), branch="feature", head=self.head, base=self.base, pr=42)
        self.receipt = dict(number=42, branch="feature", base=self.base, head=self.head, full=False)
        self.pr = dict(host="github.com", repository="sknowledge1/Coldplate", number=42,
                       headBranch="feature", baseBranch="main", headSha=self.head, behindBy=0,
                       state="open", isDraft=False, mergeability="mergeable", unresolvedThreads=0,
                       checks=dict(pending=0, passed=1, failed=[]),
                       checkRuns=[dict(name="Check", status="success", required=True)])

    def approve(self):
        self.job["review"] = review(self.job, self.receipt, "second", "pass", "Replayed the customer workflow")

    def test_recovery(self):
        info = inspect_checkout(self.job)
        self.assertEqual((info["ahead"], info["behind"], info["problems"]), (1, 0, []))
        self.assertEqual(revision(self.path, self.base, "feature"), self.head)
        (self.path / "pending").write_text("keep")
        marker = self.path / ".git/MERGE_HEAD"
        marker.write_text(self.base + "\n")
        info = inspect_checkout(self.job)
        self.assertTrue(info["dirty"])
        self.assertEqual(info["operation"], "MERGE_HEAD")
        with self.assertRaisesRegex(ValueError, "unfinished"):
            revision(self.path, self.base, "feature")
        marker.unlink()
        with self.assertRaisesRegex(ValueError, "uncommitted"):
            revision(self.path, self.base, "feature")
        self.assertEqual((self.path / "pending").read_text(), "keep")
        self.assertTrue(inspect_checkout(dict(self.job, path=str(self.path / "gone")))["problems"])

    def test_verify_requires_integrated_change(self):
        self.git("switch", "-q", "main")
        new = self.commit("main", "Moved")
        self.git("update-ref", MAIN, new)
        self.git("switch", "-q", "feature")
        with self.assertRaisesRegex(ValueError, "origin/main moved"):
            revision(self.path, self.base, "feature")
        with self.assertRaisesRegex(ValueError, "integrate"):
            revision(self.path, new, "feature")
        self.git("switch", "-qc", "empty", "main")
        with self.assertRaisesRegex(ValueError, "empty"):
            revision(self.path, new, "empty")
        with self.assertRaisesRegex(ValueError, "branch"):
            revision(self.path, new, "feature")

    def test_independent_review(self):
        for reviewer, verdict, detail in [(" First ", "pass", "OK"), ("", "pass", "OK"),
                                          ("second", "fail", "problem"), ("second", "pass", "  ")]:
            with self.subTest(reviewer=reviewer, verdict=verdict), self.assertRaises(ValueError):
                review(self.job, self.receipt, reviewer, verdict, detail)
        for change in [dict(branch="other"), dict(number=41), dict(head=self.base), dict(base=self.head)]:
            with self.subTest(change=change), self.assertRaises(ValueError):
                review(self.job, self.receipt | change, "second", "pass", "Replayed")
        with self.assertRaises(ValueError):
            merge_ready(self.job, self.pr)
        self.approve()
        merge_ready(self.job, self.pr)
        with self.assertRaises(ValueError):
            merge_ready(dict(self.job, owner="third"), self.pr)
        self.commit("later", "Changed")
        with self.assertRaisesRegex(ValueError, "head moved"):
            merge_ready(self.job, self.pr)

    def test_remote_gates(self):
        self.approve()
        cases = [
            dict(number=43), dict(repository="other"), dict(headSha=self.base), dict(baseBranch="other"),
            dict(headBranch="other"), dict(behindBy=1), dict(state="closed"), dict(isDraft=True),
            dict(mergeability="unknown"), dict(unresolvedThreads=1), dict(unresolvedThreadsTruncated=True),
            dict(reviewDecision="CHANGES_REQUESTED"), dict(checks=None), dict(checkRuns=[]),
            dict(checkRuns=[dict(name="Check", status="success", placeholder=True)]),
            dict(checkRuns=self.pr["checkRuns"] + [dict(name="extra", status="skipped", required=True)])
        ]
        for change in [dict(pending=1), dict(passed=0), dict(incomplete=True), dict(failed=["Test"])]:
            cases.append(dict(checks=self.pr["checks"] | change))
        for change in cases:
            with self.subTest(change=change), self.assertRaises(ValueError):
                merge_ready(self.job, self.pr | change)

    def test_an_empty_count_asks_github(self):
        self.approve()
        unknown, run, asked = self.pr | dict(behindBy=None), subprocess.run, []

        def answer(base=self.base, behind=0, code=0, error=None):
            def fake(cmd, *args, **options):
                if cmd[0] != "gh":
                    return run(cmd, *args, **options)
                asked.append(cmd)
                if error:
                    raise error
                body = json.dumps(dict(base_commit=dict(sha=base), behind_by=behind))
                return subprocess.CompletedProcess(cmd, code, body, "gh: failed" if code else "")
            return patch("assurance.subprocess.run", fake)

        with answer():
            merge_ready(self.job, unknown)
            self.assertEqual(asked, [["gh", "api", f"repos/sknowledge1/Coldplate/compare/main...{self.head}"]])
            merge_ready(self.job, self.pr)
            self.assertEqual(len(asked), 1)
            missing = {key: value for key, value in self.pr.items() if key != "behindBy"}
            for pr in (missing, unknown | dict(mergeability="conflicting"), unknown | dict(unresolvedThreads=1)):
                with self.subTest(pr=pr), self.assertRaises(ValueError):
                    merge_ready(self.job, pr)
        for case, why in [(dict(behind=1), "needs an update"), (dict(behind=None), "needs an update"),
                          (dict(base=self.head), "origin/main moved"), (dict(code=1), "gh: failed"),
                          (dict(error=FileNotFoundError("gh")), "did not answer"),
                          (dict(error=subprocess.TimeoutExpired("gh", 60)), "did not answer")]:
            with self.subTest(case=case), answer(**case), self.assertRaisesRegex(ValueError, why):
                merge_ready(self.job, unknown)

    def test_verified_squash(self):
        self.approve()
        self.git("switch", "-q", "main")
        sha = self.commit("after", "Feature (#42)")
        with self.assertRaises(ValueError):
            merged(self.job, sha)
        self.git("update-ref", MAIN, sha)
        merged(self.job, sha)
        for change in [dict(head=self.base), dict(base=self.head), dict(pr=41)]:
            with self.subTest(change=change), self.assertRaises(ValueError):
                merged(self.job | change, sha)


if __name__ == "__main__":
    unittest.main()
