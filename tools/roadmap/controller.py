import fcntl
import secrets
import shutil
from datetime import datetime, timezone
from pathlib import Path

import assurance
import nightly
from allocation import FINISHED, LIMITS, POLICY, approved, in_mode, select, work
from storage import Store, directory, git, persist, read, require
from regenerate import derived


def check_note(value):
    require(value and value.strip() and len(value) <= 1500, "supply a short, nonempty reason or evidence reference")
    return value.strip()


class Campaign(Store):
    def control(self, action, now, mode=None):
        if action == "stop":
            self.flag.touch()
        with self.locked():
            state = self.state
            if action == "resume":
                require(not self.flag.exists() and state["status"] == "paused", "only a paused campaign may resume")
            if action == "start":
                require(state["status"] != "running" or self.flag.exists(), "campaign already running")
            if action == "pause":
                require(state["status"] != "stopped" and not self.flag.exists(), "campaign stopped")
            if action in ("start", "resume"):
                require(read(self.folder / "scope.json"), "no approved scope")
                state["status"] = "running"
            elif action in ("pause", "stop"):
                state["status"] = "paused" if action == "pause" else "stopped"
            elif action == "redirect":
                require(mode in POLICY["modes"], "choose an operating mode")
                self.load()
                self.park(now, mode)
                state["mode"] = mode
            else:
                raise ValueError("unknown action")
            state["epoch"] += 1
            state["lease"] = None
            self.log(now, action, detail=state["mode"])
            if action == "redirect":
                self.commit()
            else:
                persist(self.statefile, state)
            if action == "start":
                self.flag.unlink(missing_ok=True)
            return {"status": state["status"], "mode": state["mode"], "epoch": state["epoch"]}

    def check(self, token, now):
        require(self.state["status"] == "running" and not self.flag.exists(), "campaign paused or stopped")
        lease = self.state["lease"]
        require(lease and lease["token"] == token and now < lease["until"], "expired or invalid cycle")

    def renew(self, token, now):
        self.check(token, now)
        lease = self.state["lease"]
        lease.update(seen=now, until=now + LIMITS["idle_seconds"])

    def begin(self, now):
        folder = self.folder / "nightly"
        folder.mkdir(exist_ok=True)
        with (folder / "nightly.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            require(not nightly.pending(self.folder, now), "overnight verification queued")
            return self.start_cycle(now)

    def start_cycle(self, now):
        lease = self.state["lease"]
        require(self.state["status"] == "running" and not self.flag.exists(), "campaign paused or stopped")
        require(not lease or now >= lease["until"], "coordinator cycle already active")
        day = datetime.fromtimestamp(now, timezone.utc).date()
        nightly.retire_abandoned(self.folder / "nightly" / f"{day}.json")
        for job in self.state["jobs"].values():
            job.pop("activity", None)
        token = secrets.token_hex(12)
        self.state["lease"] = dict(token=token, started=now, seen=now, until=now + LIMITS["idle_seconds"])
        self.log(now, "resume-cycle" if lease else "begin")
        pending = self.inspect()
        persist(self.statefile, self.state)
        return dict(self.state["lease"], mode=self.state["mode"], pending=pending)

    def inspect(self):
        jobs = {}
        for key, job in self.state["jobs"].items():
            if job["phase"] in FINISHED:
                continue
            info = dict(job)
            if job.get("path"):
                info["checkout"] = assurance.inspect_checkout(job)
            jobs[key] = info
        return jobs

    def dispatch(self, now, slots):
        require(shutil.disk_usage(self.root).free >= LIMITS["minimum_free_gib"] * 2**30, "low disk space")
        self.park(now, self.state["mode"])
        for key, job in self.state["jobs"].items():
            if job["phase"] not in FINISHED:
                self.claim(key)
        require(not nightly.pending(self.folder, now), "overnight verification queued")
        ranked = work.schedule(self.tasks, self.queue, slots)
        self.queue["capacity"] = slots
        keys = select(self.tasks, ranked, self.approvals, self.state, slots)
        assignments = {}
        for key in keys:
            task = self.tasks[key]
            owner = "worker-" + secrets.token_hex(5)
            branch = f"roadmap/{key}-{owner[7:]}"
            job = self.state.setdefault("waiting", {}).pop(key, None)
            attempts = job.get("attempts", 0) if job else 0
            if job and job["scope"] != self.approvals[key]["identity"]:
                self.state.setdefault("archive", []).append(dict(job, task=key))
                job = None
            if job is None:
                job = dict(phase="assigned", owner=owner, branch=branch, attempts=attempts,
                           note=task.get("next_action") or task["title"])
            else:
                owner = job["owner"]
            job.pop("activity", None)
            job["scope"] = self.approvals[key]["identity"]
            job["title"] = task["title"]
            job["resource"] = task.get("resource", "build")
            self.state["jobs"][key] = job
            self.queue["claims"][key] = {"task": task, "owner": owner}
            self.log(now, "assigned", key, owner)
            assignments[key] = dict(job, resource=task.get("resource", "build"), paths=task["paths"], acceptance=task["acceptance"],
                                    stream=task["stream"], priority=self.approvals[key]["priority"])
        return assignments

    def claim(self, key):
        job = self.state["jobs"][key]
        task = self.tasks[key]
        require(approved(task, self.approvals.get(key)) and job["scope"] == self.approvals[key]["identity"],
                "task left the approved scope")
        require(not task["blockers"] and all(self.tasks[d]["status"] == "done" for d in task["requires"]),
                "prerequisites changed")
        require(self.queue["claims"].get(key) == {"task": task, "owner": job["owner"]},
                "claim has changed, reconcile before continuing")
        return job

    def bind(self, job, path):
        path = Path(path).resolve(strict=True)
        require(directory(path) == self.root and Path(git(path, "rev-parse", "--show-toplevel")) == path
                and path != self.root.parents[2], "use a linked checkout in this repository")
        require(git(path, "branch", "--show-current") == job["branch"], "wrong branch")
        require(not job.get("path") or job["path"] == str(path), "already bound to another checkout")
        job.update(path=str(path), phase="working", base=git(path, "rev-parse", "origin/main"),
                   head=git(path, "rev-parse", "HEAD"))

    def park(self, now, mode):
        limits = LIMITS | POLICY["modes"][mode]
        remaining, builds = limits["workers"], limits["builds"]
        for key, job in list(self.state["jobs"].items()):
            if job["phase"] in FINISHED:
                continue
            task = self.tasks.get(key)
            entry = self.approvals.get(key)
            claim = self.queue["claims"].get(key)
            valid = (task and approved(task, entry) and claim == {"owner": job["owner"], "task": task}
                     and not task["blockers"] and all(self.tasks[d]["status"] == "done" for d in task["requires"]))
            build = task and task.get("resource", "build") == "build"
            if valid and remaining and (builds or not build) and in_mode(task, entry["priority"], POLICY["modes"][mode]):
                remaining -= 1
                builds -= int(build)
                continue
            if claim and claim["owner"] == job["owner"]:
                del self.queue["claims"][key]
            self.log(now, "suspended" if valid else "stale", key, mode)
            if valid:
                self.state.setdefault("waiting", {})[key] = self.state["jobs"].pop(key)
            else:
                job.update(phase="blocked", note="Review changed scope, prerequisites or reservation")

    def reopen(self, key, now, reason, likely=None):
        job = self.state["jobs"][key]
        require(job["phase"] in ("observed", "blocked"), "cannot reopen an active or merged task")
        require(approved(self.tasks[key], self.approvals.get(key)), "outside approved scope")
        require(key not in self.queue["claims"], "task already claimed")
        attempts = job.get("attempts", 0)
        if attempts >= LIMITS["attempts"]:
            require(likely, "two attempts failed, ask Fable 5.2 whether a user is likely to see this")
            self.log(now, "likely", key, check_note(likely))
            attempts = LIMITS["attempts"] - 1
        self.state.setdefault("archive", []).append(dict(job, task=key))
        self.log(now, "reopened", key, check_note(reason))
        if job.get("path"):
            job.pop("review", None)
            job.update(phase="working", attempts=attempts, note=reason)
            self.state.setdefault("waiting", {})[key] = job
        del self.state["jobs"][key]

    def preflight(self, key):
        job = self.claim(key)
        task = self.tasks[key]
        require(task.get("resource", "build") == "build" and job.get("path"), "need a build reservation")
        path = Path(job["path"])
        require(directory(path) == self.root, "checkout changed repository")
        base = git(path, "rev-parse", "origin/main")
        head = assurance.revision(path, base, job["branch"])
        names = git(path, "diff", "--no-renames", "--name-only", "-z", base, head).split("\0")
        sources = [name for name in names if name and not derived(name)]
        paths = [p.partition("#")[0] for p in task["paths"]]
        require(sources and all(any(name == p or Path(p) in Path(name).parents for p in paths)
                                for name in sources), "review paths and reserve all source edits")
        return dict(head=head, base=base, branch=job["branch"])

    def change(self, key, action, now, **fields):
        job = self.claim(key)
        phase = job["phase"]
        require(phase not in FINISHED, "task already closed")
        note = fields.get("note")
        job.pop("activity", None)
        if action == "focus":
            job["activity"] = check_note(note)
        elif action == "bind":
            require(phase == "assigned", "checkout already assigned")
            require(self.tasks[key].get("resource", "build") == "build", "desk tasks cannot publish")
            self.bind(job, fields["path"])
        elif action == "checkpoint":
            job["note"] = check_note(note)
        elif action == "publish":
            require(phase in ("working", "published", "reviewed"), "bind a checkout before publication")
            revision = self.preflight(key)
            number = fields["pr"]
            require(type(number) is int and number > 0 and job.get("pr", number) == number, "wrong PR")
            require(all(k == key or other.get("pr") != number for k, other in self.state["jobs"].items()),
                    "PR already assigned")
            job.pop("review", None)
            job.update(phase="published", pr=number, **revision)
        elif action == "review":
            require(phase == "published", "publish and verify this revision first")
            receipt = read(self.root.parent / "integration" / f"checked-{job['pr']}.json")
            review = assurance.review(job, receipt, fields["reviewer"], "pass", check_note(note))
            job.update(phase="reviewed", review=review, receipt=receipt)
        elif action == "merged":
            require(phase == "reviewed", "independent review missing")
            assurance.merged(job, fields["sha"])
            job.update(phase="merged", merged=fields["sha"])
        elif action == "observe":
            require(phase == "assigned", "only an unbound assignment can close on an observation")
            reviewer = check_note(fields["reviewer"])
            require(reviewer.casefold() != job["owner"].casefold(), "independent review missing")
            row = read(self.root / "submissions" / (key + ".json"))
            require(row["task"] == key and row["title"] == self.tasks[key]["title"] and row["owner"] == job["owner"]
                    and row["source"].strip() and row["observation"].strip(), "missing or stale submission")
            job.update(phase="observed", reviewer=reviewer, note=check_note(note), observation=row)
        elif action in ("fail", "block"):
            job["note"] = check_note(note)
            if job.pop("review", None):
                job["phase"] = "published"
            job["attempts"] += int(action == "fail")
            if action == "block" or job["attempts"] >= LIMITS["attempts"]:
                job["phase"] = "blocked"
        else:
            raise ValueError("unknown transition")
        if job["phase"] in FINISHED:
            del self.queue["claims"][key]
        self.log(now, action, key, note or "")
        return job

    def handoff(self, key, pr):
        job = self.claim(key)
        require(job["phase"] == "reviewed", "review missing")
        self.preflight(key)
        receipt = read(self.root.parent / "integration" / f"checked-{job['pr']}.json")
        require(receipt == job["receipt"], "verification receipt changed, repeat review")
        assurance.merge_ready(job, pr)
        return dict(repository="sknowledge1/Coldplate", number=job["pr"],
                    expectedHeadSha=job["head"], method="squash")
