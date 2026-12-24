import fcntl
import secrets
import shutil
from datetime import datetime, timezone
from pathlib import Path

import assurance
import nightly
from allocation import FINISHED, LIMITS, POLICY, approved, bundles, identity, in_mode, ranked, related, resumable, unmet, work
from storage import Store, directory, git, live, persist, read, require, working
from regenerate import derived


REASON, NEXT_STEP = 1500, 4000


def unreview(job):
    if job["phase"] in ("published", "reviewed"):
        job.pop("review", None)
        job.pop("receipt", None)
        job["phase"] = "published"


def check_note(value, limit=REASON):
    text = (value or "").strip()
    require(text, "the note is empty. Give a short reason or evidence reference")
    require(len(text) <= limit, f"the note is {len(text)} characters, the limit is {limit}. Nothing was saved")
    return text


def reservation(task, job):
    claim = {"task": task, "owner": job["owner"]}
    if job.get("extra_paths"):
        claim["extra_paths"] = job["extra_paths"]
    return claim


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
            state.update(lease=None, workers={})
            self.log(now, action, detail=state["mode"])
            if action == "redirect":
                self.commit()
            else:
                persist(self.statefile, state)
            if action == "start":
                self.flag.unlink(missing_ok=True)
            return {"status": state["status"], "mode": state["mode"], "epoch": state["epoch"]}

    def check(self, token, now, task=None):
        require(self.state["status"] == "running" and not self.flag.exists(), "campaign paused or stopped")
        owner = self.state["jobs"].get(task, {}).get("owner")
        for lease in (self.state["lease"], live(self.state, now).get(owner)):
            if lease and lease["token"] == token and now < lease["until"]:
                return lease
        raise ValueError("expired or invalid token, or one lent for another task")

    def renew(self, token, now, task=None):
        self.check(token, now, task).update(seen=now, until=now + LIMITS["idle_seconds"])

    def lend(self, key, now):
        owner = self.claim(key)["owner"]
        require(not nightly.pending(self.folder, now), "overnight verification queued")
        require(owner not in live(self.state, now), "a worker or reviewer is still live on this task")
        lease = dict(token=secrets.token_hex(12), seen=now, until=now + LIMITS["idle_seconds"])
        self.state.setdefault("workers", {})[owner] = lease
        self.log(now, "lent", key, owner)
        return dict(token=lease["token"], owner=owner, until=lease["until"])

    def release(self, key, now):
        owner = self.state["jobs"][key]["owner"]
        require(owner in live(self.state, now), "no worker or reviewer is live on this task")
        del self.state["workers"][owner]
        for member in self.members(key):
            self.state["jobs"][member].pop("activity", None)
        self.log(now, "released", key)
        return {"released": key}

    def commit(self):
        self.state["workers"] = {owner: lease for owner, lease in self.state.get("workers", {}).items()
                                 if owner in working(self.state)}
        super().commit()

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
        workers = live(self.state, now)
        for job in self.state["jobs"].values():
            if job.get("owner") not in workers:
                job.pop("activity", None)
        token = secrets.token_hex(12)
        self.state["lease"] = dict(token=token, started=now, seen=now, until=now + LIMITS["idle_seconds"])
        self.log(now, "resume-cycle" if lease else "begin")
        pending = self.inspect(now)
        persist(self.statefile, self.state)
        return dict(self.state["lease"], mode=self.state["mode"], pending=pending)

    def inspect(self, now):
        jobs = {}
        workers = live(self.state, now)
        for key, job in self.state["jobs"].items():
            if job["phase"] in FINISHED:
                continue
            info = dict(job)
            if job.get("owner") in workers:
                info["live"] = workers[job["owner"]]["until"]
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
        graph = work.schedule(self.tasks, self.queue, slots)
        self.queue["capacity"] = slots
        assignments = {}
        for key, *members in bundles(self.tasks, graph, self.approvals, self.state, slots):
            task = self.tasks[key]
            owner = "worker-" + secrets.token_hex(5)
            branch = f"roadmap/{key}-{owner[7:]}"
            waiting = self.state.setdefault("waiting", {})
            kept = resumable(self.state, self.tasks, key)
            former = waiting[key].get("bundle") if kept else None
            back = [key, *(m for m in members if m in (former or ()) and resumable(self.state, self.tasks, m)
                           and waiting[m]["owner"] == waiting[key]["owner"])]
            job = waiting.pop(key, None)
            attempts = job.get("attempts", 0) if job else 0
            if job and not kept:
                self.state.setdefault("archive", []).append(dict(job, task=key))
                job = None
            if job is None:
                job = dict(phase="assigned", owner=owner, branch=branch, attempts=attempts,
                           note=task.get("next_action") or task["title"])
            else:
                owner = job["owner"]
            job.pop("activity", None)
            job["scope"] = identity(work.reserved(task, job))
            job["title"] = task["title"]
            job["resource"] = task.get("resource", "build")
            self.state["jobs"][key] = job
            self.queue["claims"][key] = reservation(task, job)
            self.log(now, "assigned", key, owner)
            for member in back[1:]:
                self.state["jobs"][member] = waiting.pop(member)
                self.queue["claims"][member] = reservation(self.tasks[member], self.state["jobs"][member])
            for member in back if former else ():
                self.state["jobs"][member].pop("activity", None)
                self.state["jobs"][member]["bundle"] = list(back)
            for member in [k for k in former or () if k not in back]:
                waiting.get(member, {}).pop("bundle", None)
                for other in back:
                    unreview(self.state["jobs"][other])
                self.log(now, "left", key, member)
            for member in members:
                if member not in back:
                    self.enlist(member, key)
                self.log(now, "assigned", member, owner)
            for member in (key, *members):
                task = work.reserved(self.tasks[member], self.state["jobs"][member])
                assignments[member] = dict(self.state["jobs"][member], resource=task.get("resource", "build"),
                                           paths=task["paths"], acceptance=task["acceptance"], stream=task["stream"],
                                           priority=self.approvals[member]["priority"])
        return assignments

    def members(self, key):
        return self.state["jobs"][key].get("bundle", [key])

    def enlist(self, key, lead):
        task = self.tasks[key]
        first = self.state["jobs"][lead]
        old = self.state.setdefault("waiting", {}).pop(key, None)
        if old:
            self.state.setdefault("archive", []).append(dict(old, task=key))
        group = [*self.members(lead), key]
        job = {k: first[k] for k in ("phase", "owner", "branch", "path", "base", "head") if k in first}
        job.update(attempts=old.get("attempts", 0) if old else 0, note=task.get("next_action") or task["title"],
                   scope=identity(task), title=task["title"], resource=task.get("resource", "build"))
        self.state["jobs"][key] = job
        for member in group:
            self.state["jobs"][member]["bundle"] = list(group)
        self.queue["claims"][key] = {"task": task, "owner": job["owner"]}
        return job

    def leave(self, key, now):
        rest = [k for k in self.state["jobs"][key].get("bundle", [key]) if k != key]
        if not rest:
            return
        del self.state["jobs"][key]["bundle"]
        for other in (key, *rest):
            unreview(self.state["jobs"][other])
        gone = {key}
        for other in rest:
            if other in self.tasks and gone & set(unmet(self.tasks, other, ())):
                gone.add(other)
        keep = [k for k in rest if k not in gone]
        for other in rest:
            job = self.state["jobs"][other]
            if other in gone:
                job.pop("bundle")
            else:
                job["bundle"] = list(keep)
            if other in gone and job["phase"] not in FINISHED:
                if self.queue["claims"].get(other, {}).get("owner") == job["owner"]:
                    del self.queue["claims"][other]
                self.log(now, "suspended", other, "needs " + key)
                self.state.setdefault("waiting", {})[other] = self.state["jobs"].pop(other)

    def join(self, key, lead, now):
        group = self.members(lead)
        first = self.state["jobs"][lead]
        for member in group:
            self.claim(member)
        require(first["phase"] in ("assigned", "working") and "pr" not in first, "the assignment is already published")
        limits = LIMITS | POLICY["modes"][self.state["mode"]]
        require(len(group) < limits["bundle"], "the bundle is full")
        graph = work.schedule(self.tasks, self.queue, self.queue.get("capacity", 0))
        require(key in ranked(self.tasks, graph, self.approvals, self.state, chained=True)
                and not {"pr", "path"} & set(self.state.get("waiting", {}).get(key, {})),
                "not a ready, approved task in this mode")
        require(not unmet(self.tasks, key, group), "a prerequisite outside this assignment is not done")
        task = self.tasks[key]
        require(any(related(self.tasks[member], task) for member in group), "needs the same area and overlapping paths")
        self.check_paths(group, task["paths"])
        job = self.enlist(key, lead)
        self.log(now, "joined", key, lead)
        return job

    def check_paths(self, group, paths):
        others = [work.reserved(c["task"], c) for k, c in self.queue["claims"].items() if k not in group]
        others += [t for t in self.tasks.values() if t["status"] == "active"]
        require(not any(work.overlap(t["paths"], paths) for t in others), "paths reserved by another assignment")

    def amend(self, key, owner, path, note, now):
        reason = check_note(note)
        require(not nightly.pending(self.folder, now), "overnight verification queued")
        group = self.members(key)
        for member in group:
            job = self.claim(member)
            task = self.tasks[member]
            require(job["owner"] == owner, "assignment changed owner")
            require(job["phase"] in ("assigned", "working") and "pr" not in job, "assignment already published")
            require(in_mode(task, self.approvals[member]["priority"], POLICY["modes"][self.state["mode"]]),
                    "task outside the current mode")
            require(job["scope"] == identity(work.reserved(task, job)), "assignment changed scope")
        job = self.state["jobs"][key]
        task = self.tasks[key]
        target = Path(path)
        root = Path(job["path"]) if job.get("path") else self.root.parents[2]
        require(path.strip() and path == str(target) and target.parts and not target.is_absolute()
                and ".." not in target.parts and ".git" not in target.parts and "#" not in path
                and not (root / target).is_dir(), "supply one relative file path")
        self.check_paths(group, [path])
        require(path not in work.reserved(task, job)["paths"], "file already reserved")
        job["extra_paths"] = [*job.get("extra_paths", []), path]
        job["scope"] = identity(work.reserved(task, job))
        self.queue["claims"][key] = reservation(task, job)
        for member in group:
            self.state["jobs"][member].pop("preflight", None)
        self.log(now, "amended", key, dict(owner=owner, path=path, reason=reason))
        return job

    def claim(self, key):
        job = self.state["jobs"][key]
        task = self.tasks[key]
        require(approved(task, self.approvals.get(key)), "task left the approved scope")
        require(not task["blockers"] and not unmet(self.tasks, key, self.members(key)), "prerequisites changed")
        require(self.queue["claims"].get(key) == reservation(task, job),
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
        seated, suspended = set(), []
        for key, job in list(self.state["jobs"].items()):
            if job["phase"] in FINISHED or key not in self.state["jobs"]:
                continue
            task = self.tasks.get(key)
            entry = self.approvals.get(key)
            claim = self.queue["claims"].get(key)
            valid = (task and approved(task, entry) and claim == reservation(task, job)
                     and not task["blockers"] and not unmet(self.tasks, key, job.get("bundle", [key])))
            build = task and task.get("resource", "build") == "build"
            seat = job["owner"] in seated or remaining and (builds or not build)
            if valid and seat and in_mode(task, entry["priority"], POLICY["modes"][mode]):
                if job["owner"] not in seated:
                    remaining -= 1
                    builds -= int(build)
                seated.add(job["owner"])
                continue
            if claim and claim["owner"] == job["owner"]:
                del self.queue["claims"][key]
            self.log(now, "suspended" if valid else "stale", key, mode)
            if valid:
                suspended.append(key)
            else:
                self.leave(key, now)
                job.update(phase="blocked", note="Review changed scope, prerequisites or reservation")
        for key in suspended:
            if key in self.state["jobs"]:
                if not set(self.members(key)) <= set(suspended):
                    self.leave(key, now)
                self.state.setdefault("waiting", {})[key] = self.state["jobs"].pop(key)

    def reopen(self, key, now, reason, likely=None):
        job = self.state["jobs"][key]
        require(job["phase"] in ("observed", "blocked"), "cannot reopen an active or merged task")
        require(approved(self.tasks[key], self.approvals.get(key)), "outside approved scope")
        require(key not in self.queue["claims"], "task already claimed")
        attempts = job.get("attempts", 0)
        if attempts >= LIMITS["attempts"]:
            require(likely, "two attempts failed, follow the recheck in AGENTS.md to judge whether a user is likely to see this")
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
        group = self.members(key)
        for member in group:
            self.claim(member)
        task = self.tasks[key]
        require(task.get("resource", "build") == "build" and job.get("path"), "need a build reservation")
        path = Path(job["path"])
        require(directory(path) == self.root, "checkout changed repository")
        base = git(path, "rev-parse", "origin/main")
        head = assurance.revision(path, base, job["branch"])
        names = git(path, "diff", "--no-renames", "--name-only", "-z", base, head).split("\0")
        sources = [name for name in names if name and not derived(name)]
        paths = [p.partition("#")[0] for member in group for p in self.tasks[member]["paths"]]
        extra = {p for member in group for p in self.state["jobs"][member].get("extra_paths", [])}
        require(sources and all(name in extra or any(name == p or Path(p) in Path(name).parents for p in paths)
                                for name in sources), "review paths and reserve all source edits")
        revision = dict(head=head, base=base, branch=job["branch"])
        for member in group:
            self.state["jobs"][member]["preflight"] = revision
        return revision

    def change(self, key, action, now, **fields):
        group = [key] if action == "block" else self.members(key)
        for member in group:
            self.step(member, action, now, **fields)
        for member in group:
            job = self.state["jobs"].get(member)
            if job and job["phase"] == "blocked" and "bundle" in job:
                self.leave(member, now)
        return self.state["jobs"].get(key) or self.state["waiting"][key]

    def step(self, key, action, now, **fields):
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
            job["report" if fields.get("worker") else "note"] = check_note(note, NEXT_STEP)
        elif action == "publish":
            require(phase in ("working", "published", "reviewed"), "bind a checkout before publication")
            revision = self.preflight(key)
            number = fields["pr"]
            require(type(number) is int and number > 0 and job.get("pr", number) == number, "wrong PR")
            require(all(other.get("owner") == job["owner"] or other.get("pr") != number
                        for other in self.state["jobs"].values()), "PR already assigned")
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
            require(phase in ("assigned", "working") and "pr" not in job, "published work closes with its merge")
            if job.get("path"):
                info = assurance.inspect_checkout(job)
                require(info["branch"] == job["branch"] and info["dirty"] is False and info["ahead"] == 0,
                        "publish or discard the checkout's changes on its own branch first")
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

    def handoff(self, key, pr):
        job = self.claim(key)
        require(job["phase"] == "reviewed", "review missing")
        self.preflight(key)
        receipt = read(self.root.parent / "integration" / f"checked-{job['pr']}.json")
        require(receipt == job["receipt"], "verification receipt changed, repeat review")
        assurance.merge_ready(job, pr)
        return dict(repository="sknowledge1/Coldplate", number=job["pr"],
                    expectedHeadSha=job["head"], method="squash")
