import contextlib
import fcntl
import json
import os
import re
import shutil
import stat
from pathlib import Path

from allocation import FINISHED
from assurance import git, require

OUTPUT = ("target", "fuzz/target")
MARKERS = (".rustc_info.json", "CACHEDIR.TAG")
WAIT = {"merged": 3600}
LONGER = 24 * 3600
HOLD = "NO_CLEANUP"
LOG = "builds.log"


def closed(state):
    live = [dict(job, task=key) for group in ("jobs", "waiting") for key, job in state.get(group, {}).items()]
    active = {job["path"] for job in live if job.get("path") and job["phase"] not in FINISHED}
    rows = {}
    for job in [*state.get("archive", []), *live]:
        path = job.get("path")
        if isinstance(path, str) and path not in active:
            rows[path] = job
    return rows


def present(tree, name):
    folder = tree
    for part in name.split("/"):
        folder = folder / part
        try:
            info = folder.lstat()
        except FileNotFoundError:
            return None
        require(stat.S_ISDIR(info.st_mode), f"{name} is a link or not a directory")
    return folder


def checkout(root, job):
    tree = Path(job["path"])
    require(tree.is_absolute() and tree.parent == root.parents[1] / "worktrees", "outside the managed worktrees")
    link = tree / ".git"
    require(os.path.realpath(tree) == str(tree) and link.is_file() and not link.is_symlink(), "not a linked checkout")
    common = Path(git(tree, "rev-parse", "--path-format=absolute", "--git-common-dir")).resolve()
    require(common == root.parents[2] / ".git" and Path(git(tree, "rev-parse", "--show-toplevel")) == tree,
            "belongs to another repository")
    require(git(tree, "branch", "--show-current") == job["branch"], "checkout left the assigned branch")
    require(not git(tree, "ls-files", "--", *OUTPUT), "tracked files in the build output")


def measure(folder):
    device = folder.lstat().st_dev
    seen = set()
    size = 0
    locks = []

    def stop(error):
        raise error

    for parent, folders, files in os.walk(folder, onerror=stop):
        for name in [*folders, *files]:
            entry = os.path.join(parent, name)
            info = os.lstat(entry)
            require(info.st_dev == device, "holds another filesystem")
            if info.st_ino in seen:
                continue
            seen.add(info.st_ino)
            size += info.st_blocks * 512
            if stat.S_ISREG(info.st_mode) and name.startswith(".cargo") and name.endswith("lock"):
                locks.append(entry)
    return size, locks


def processes():
    found = set()
    for entry in os.scandir("/proc"):
        if not entry.name.isdigit() or int(entry.name) == os.getpid():
            continue
        links = [entry.path + "/cwd", entry.path + "/exe"]
        with contextlib.suppress(OSError):
            links.extend(item.path for item in os.scandir(entry.path + "/fd"))
        for link in links:
            with contextlib.suppress(OSError):
                found.add(os.readlink(link))
    for line in Path("/proc/self/mountinfo").read_text().splitlines():
        found.add(re.sub(r"\\([0-7]{3})", lambda match: chr(int(match[1], 8)), line.split()[4]))
    return found


def used(tree, folders, active):
    inside = tuple(str(folder) + os.sep for folder in folders)
    return any(name.startswith("/") and tree.name in name and (os.path.realpath(name) + os.sep).startswith(inside)
               for name in active)


@contextlib.contextmanager
def unlocked(locks):
    with contextlib.ExitStack() as stack:
        for name in locks:
            handle = os.open(name, os.O_RDONLY | os.O_NOFOLLOW)
            stack.callback(os.close, handle)
            try:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise ValueError("a build holds its lock") from None
        yield


def remove(folder, identity):
    require(shutil.rmtree.avoids_symlink_attacks, "no safe removal on this system")
    info = folder.lstat()
    require(stat.S_ISDIR(info.st_mode) and (info.st_dev, info.st_ino) == identity, "changed during the check")
    shutil.rmtree(folder)


def inspect(root, job, now, apply, active):
    tree = Path(job["path"])
    row = dict(path=str(tree), task=job.get("task"), phase=job["phase"] if job["phase"] in FINISHED else "replaced")
    if not any(os.path.lexists(tree / name) for name in OUTPUT):
        return None
    since = job.get("updated")
    require(type(since) is int, "no closing time recorded")
    period = WAIT.get(job["phase"], LONGER)
    if now - since < period:
        return dict(row, result="kept", wait=period - (now - since), reason=f"closed less than {period // 3600} h ago")
    checkout(root, job)
    folders = [folder for name in OUTPUT if (folder := present(tree, name))]
    for folder in folders:
        require(any((folder / marker).is_file() and not (folder / marker).is_symlink() for marker in MARKERS),
                f"{folder.relative_to(tree)} is not marked as Cargo output")
    require(not apply or not os.path.lexists(root / "campaign" / HOLD), f"{HOLD} hold")
    size = 0
    locks = []
    identities = []
    for folder in folders:
        info = folder.lstat()
        identities.append((info.st_dev, info.st_ino))
        amount, found = measure(folder)
        size += amount
        locks.extend(found)
    row.update(folders=[str(folder.relative_to(tree)) for folder in folders], bytes=size)
    require(not used(tree, folders, active()), "a process or mount is using it")
    with unlocked(locks):
        if not apply:
            return dict(row, result="would remove")
        for folder, identity in zip(folders, identities):
            try:
                remove(folder, identity)
            except OSError as error:
                raise ValueError(f"removal stopped: {error}") from error
    return dict(row, result="removed")


def sweep(root, state, now, apply):
    rows = []
    cache = []

    def active():
        if not cache:
            cache.append(processes())
        return cache[0]

    for path, job in sorted(closed(state).items()):
        try:
            row = inspect(root, job, now, apply, active)
        except (OSError, ValueError, KeyError, TypeError) as error:
            row = dict(path=path, task=job.get("task"), phase=job.get("phase"), result="kept", reason=str(error))
        if row:
            rows.append(row)
    return rows


def record(root, rows, now):
    path = root / "campaign" / LOG
    last = {}
    if path.is_file():
        for line in path.read_text().splitlines():
            entry = json.loads(line)
            last[entry["path"]] = (entry["result"], entry.get("reason"))
    with path.open("a") as log:
        for row in rows:
            if row["result"] != "kept" or last.get(row["path"]) != ("kept", row.get("reason")):
                log.write(json.dumps(dict(row, at=now)) + "\n")


def release(root, state, now):
    rows = []
    with contextlib.suppress(OSError, ValueError, KeyError, TypeError):
        rows = [row for row in sweep(root, state, now, True) if "wait" not in row]
        record(root, rows, now)
    return rows


def size(amount):
    return f"{amount / 2**30:.1f} GiB"


def report(root, state, now, apply):
    rows = sweep(root, state, now, apply)
    if apply:
        record(root, [row for row in rows if "wait" not in row], now)
    wanted = "removed" if apply else "would remove"
    total = sum(row["bytes"] for row in rows if row["result"] == wanted)
    for row in rows:
        if "bytes" in row:
            row["size"] = size(row["bytes"])
    return dict(apply=apply, hold=os.path.lexists(root / "campaign" / HOLD), result=wanted,
                bytes=total, size=size(total), checkouts=rows)
