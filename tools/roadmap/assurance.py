import json
import os
import re
import subprocess
from pathlib import Path

MAIN = "refs/remotes/origin/main"
SHA = re.compile("[0-9a-f]{40}")
OPERATIONS = ("MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-apply", "rebase-merge",
              "sequencer", "BISECT_START", "index.lock")


def require(ok, why):
    if not ok:
        raise ValueError(why)


def git(path, *args):
    require(not {"GIT_DIR", "GIT_COMMON_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE"} & os.environ.keys(),
            "unset Git path overrides")
    try:
        result = subprocess.run(["git", "--no-optional-locks", "--no-replace-objects", *args], cwd=path,
                                capture_output=True, text=True, errors="replace", timeout=15)
    except subprocess.TimeoutExpired as error:
        raise ValueError("Git inspection timed out") from error
    require(result.returncode == 0, result.stderr.strip() or f"git {args[0]} failed")
    return result.stdout.rstrip("\n")


def checkout(path):
    require(path.is_absolute() and path.resolve() == Path(git(path, "rev-parse", "--show-toplevel")),
            "use an absolute checkout root")


def inspect_checkout(job):
    info = dict(branch=None, head=None, base=None, dirty=None, operation=None, ahead=None, behind=None, problems=[])
    issues = info["problems"]
    if not job.get("path"):
        issues.append("no checkout recorded")
        return info
    try:
        path = Path(job["path"])
        checkout(path)
        info["branch"] = git(path, "branch", "--show-current")
        info["head"] = git(path, "rev-parse", "--verify", "HEAD")
        directory = Path(git(path, "rev-parse", "--absolute-git-dir"))
        info["operation"] = next((name for name in OPERATIONS if (directory / name).exists()), None)
        info["dirty"] = bool(git(path, "status", "--porcelain", "--untracked-files=normal", "--ignore-submodules=none"))
        if not info["branch"] or info["branch"] == "main" or info["branch"] != job.get("branch"):
            issues.append("wrong branch or detached HEAD")
        if job.get("head") and info["head"] != job["head"]:
            issues.append("checkout head moved")
        if info["operation"]:
            issues.append("unfinished operation " + info["operation"])
        if info["dirty"]:
            issues.append("uncommitted changes")
        info["base"] = git(path, "rev-parse", "--verify", MAIN)
        if job.get("base") and info["base"] != job["base"]:
            issues.append("origin/main moved")
        counts = git(path, "rev-list", "--left-right", "--count", info["head"] + "..." + info["base"])
        info["ahead"], info["behind"] = map(int, counts.split())
        if info["behind"]:
            issues.append("integrate origin/main")
    except (TypeError, ValueError, OSError) as error:
        issues.append(str(error))
    return info


def revision(path, base, branch):
    require(isinstance(base, str) and SHA.fullmatch(base), "use the full base hash")
    info = inspect_checkout(dict(path=path, base=base, branch=branch))
    require(not info["problems"], ", ".join(info["problems"]))
    head = info["head"]
    require(info["ahead"] and git(path, "diff", "--name-only", "--no-ext-diff", base, head), "empty change")
    return head


def decision(job, reviewer, verdict, evidence):
    owner = job["owner"]
    require(all(isinstance(s, str) and s.strip() for s in (owner, reviewer, evidence)),
            "name the author and independent reviewer and provide review evidence")
    require(reviewer.strip().casefold() != owner.strip().casefold(), "reviewer must be independent")
    require(verdict == "pass", "resolve review findings before recording a pass")
    require(type(job["pr"]) is int and job["pr"] > 0, "need a PR number")
    return dict(owner=owner, reviewer=reviewer.strip(), verdict=verdict, evidence=evidence.strip(),
                head=job["head"], base=job["base"], branch=job["branch"], pr=job["pr"])


def review(job, receipt, reviewer, verdict, evidence):
    signoff = decision(job, reviewer, verdict, evidence)
    require(isinstance(receipt, dict) and receipt.get("number") == job["pr"] and
            all(receipt.get(k) == job[k] for k in ("branch", "head", "base")),
            "verification receipt is for another PR or revision")
    require(revision(Path(job["path"]), job["base"], job["branch"]) == job["head"], "review the current head")
    return signoff


def github(path):
    try:
        result = subprocess.run(["gh", "api", f"repos/sknowledge1/Coldplate/{path}"],
                                capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise ValueError("GitHub did not answer") from error
    require(result.returncode == 0, result.stderr.strip() or "GitHub refused the request")
    return json.loads(result.stdout)


def behind(job):
    data = github(f"compare/main...{job['head']}")
    require(data["base_commit"]["sha"] == job["base"], "origin/main moved")
    return data["behind_by"]


def reported(head):
    apps = {check["context"]: check.get("integration_id") for rule in github("rules/branches/main?per_page=100")
            if rule["type"] == "required_status_checks" for check in rule["parameters"]["required_status_checks"]}
    require("Check" in apps, "main does not require Check")
    runs = github(f"commits/{head}/check-runs?filter=latest&per_page=100")
    old = github(f"commits/{head}/status?per_page=100")
    require(runs["total_count"] == len(runs["check_runs"]) and old["total_count"] == len(old["statuses"]),
            "GitHub listed only some checks")
    require(old["sha"] == head and all(run["head_sha"] == head for run in runs["check_runs"]), "checks of another head")
    rows = [(run["name"], run["conclusion"] if run["status"] == "completed" else "pending", run["app"]["id"])
            for run in runs["check_runs"]] + [(status["context"], status["state"], None) for status in old["statuses"]]
    require(apps.keys() <= {name for name, *_ in rows}, "required check missing")
    require(all(apps.get(name) in (None, app) for name, _, app in rows), "required check from another app")
    fine = ("success", "neutral", "skipped")
    checks = dict(passed=sum(state in fine for _, state, _ in rows), pending=sum(state == "pending" for _, state, _ in rows),
                  failed=[name for name, state, _ in rows if state not in (*fine, "pending")])
    return checks, [dict(name=name, status=state, required=name in apps) for name, state, _ in rows]


def merge_ready(job, pr):
    signoff = job.get("review") or {}
    require(signoff == decision(job, signoff.get("reviewer"), signoff.get("verdict"), signoff.get("evidence")),
            "repeat review for this revision")
    require(pr.get("host") == "github.com" and str(pr.get("repository")).lower() == "sknowledge1/coldplate"
            and pr.get("number") == job["pr"] and pr.get("baseBranch") == "main"
            and pr.get("headBranch") == job["branch"] and pr.get("headSha") == job["head"], "wrong PR or head")
    require(pr.get("state") == "open" and pr.get("isDraft") is False
            and pr.get("behindBy", 1) in (0, None) and pr.get("mergeability") == "mergeable",
            "PR needs an update or is not ready")
    if pr["behindBy"] is None:
        require(behind(job) == 0, "PR needs an update")
    require(pr.get("unresolvedThreads") == 0 and not pr.get("unresolvedThreadsTruncated")
            and pr.get("reviewDecision") in (None, "approved", "APPROVED"), "review outstanding")
    checks, runs = pr.get("checks") or {}, pr.get("checkRuns") or []
    if not runs and not checks.get("passed") and checks.get("pending") == 0 and checks.get("failed") == []:
        checks, runs = reported(job["head"])
    require(not checks.get("incomplete") and checks.get("failed") == [] and checks.get("pending") == 0
            and type(checks.get("passed")) is int and checks["passed"] > 0, "checks missing, failed or pending")
    require(any(r.get("name") == "Check" for r in runs)
            and all(r.get("status") == "success" and not r.get("placeholder")
                    for r in runs if r.get("required") or r.get("name") == "Check"),
            "required check missing or unsuccessful")
    require(revision(Path(job["path"]), job["base"], job["branch"]) == job["head"], "head moved after review")


def merged(job, sha):
    require(all(isinstance(s, str) and SHA.fullmatch(s) for s in (sha, job["base"], job["head"])),
            "use full commit hashes")
    path = Path(job["path"])
    checkout(path)
    parents, tree, subject = git(path, "show", "-s", "--format=%P%n%T%n%s", sha).split("\n", 2)
    require(subject.endswith(f"(#{job['pr']})") and git(path, "merge-base", sha, MAIN) == sha,
            "missing PR squash on origin/main")
    require(parents == job["base"] and tree == git(path, "rev-parse", job["head"] + "^{tree}"),
            "merged tree or parent differs from verified revision")
