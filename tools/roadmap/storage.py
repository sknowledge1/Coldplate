import fcntl
import json
import os
import subprocess
import sys
from contextlib import contextmanager
from pathlib import Path

from allocation import FINISHED, HERE, work

sys.path.insert(0, str(HERE.parent))
from work import require, save


def read(path, default=None):
    if default is not None and not path.exists():
        return default
    return json.loads(path.read_text())


def git(path, *args):
    return subprocess.check_output(["git", *args], cwd=path, text=True, timeout=20).strip()


def directory(path):
    for name in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR"):
        require(name not in os.environ, f"unset {name}")
    common = git(path, "rev-parse", "--path-format=absolute", "--git-common-dir")
    return Path(common).resolve().parent / "internal_use/tools/streams"


def persist(path, data):
    save(path, data)
    with path.open("rb") as stream:
        os.fsync(stream.fileno())
    handle = os.open(path.parent, os.O_DIRECTORY)
    try:
        os.fsync(handle)
    finally:
        os.close(handle)


def working(state):
    return {job.get("owner") for job in state["jobs"].values() if job["phase"] not in FINISHED}


def live(state, now):
    return {owner: lease for owner, lease in state.get("workers", {}).items() if now < lease["until"]}


class Store:
    def __init__(self, root):
        self.root = root
        self.folder = root / "campaign"
        self.folder.mkdir(exist_ok=True, mode=0o700)
        self.flag = self.folder / "STOP"
        self.statefile = self.folder / "state.json"
        self.queuefile = root / "backlog.queue.json"
        self.journal = self.folder / "transaction.json"

    def recover(self):
        if self.journal.exists():
            pending = read(self.journal)
            current = read(self.queuefile)
            require(current["claims"] in (pending["before"], pending["queue"]["claims"]),
                    "concurrent reservation changed during recovery, reconcile the transaction")
            persist(self.queuefile, pending["queue"])
            persist(self.statefile, pending["state"])
            self.journal.unlink()

    @contextmanager
    def locked(self):
        with (self.root / "backlog.queue.lock").open("a") as stream:
            fcntl.flock(stream, fcntl.LOCK_EX)
            self.recover()
            self.state = read(self.statefile, {"status": "paused", "epoch": 0, "mode": "autonomous",
                                               "jobs": {}, "events": [], "lease": None})
            yield self

    def load(self):
        self.tasks = work.index(read(self.root / "backlog.json")["tasks"])
        self.queue = read(self.queuefile)
        self.before = dict(self.queue["claims"])
        self.slots = self.queue.get("capacity", 0)
        self.approvals = read(self.folder / "scope.json")

    def commit(self):
        if self.before != self.queue["claims"] or self.slots != self.queue.get("capacity", 0):
            result = work.schedule(self.tasks, self.queue, self.queue.get("capacity", 0),
                                   desk=self.queue.get("desk_capacity", 2))
            result["selected"] = []
            persist(self.journal, {"state": self.state, "before": self.before, "queue": result})
            self.recover()
        else:
            persist(self.statefile, self.state)

    def log(self, now, event, task="", detail=""):
        self.state["events"].append(dict(at=now, task=task, event=event, detail=detail))
        if task:
            self.state["jobs"][task]["updated"] = now
