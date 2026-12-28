import fcntl
import hashlib
import json
import os
import platform
import sqlite3
import subprocess
import sys
import time
from contextlib import closing
from functools import lru_cache
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def home():
    common = subprocess.check_output(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                                     cwd=ROOT, text=True).strip()
    private = Path(common).parent / "internal_use"
    return private / "tests/verification" if private.is_dir() else None


def digest(item):
    return hashlib.sha256(json.dumps(item, sort_keys=True).encode()).hexdigest()


def fingerprint(root, paths):
    items = []
    for name in sorted(set(map(os.fspath, paths))):
        path = root / name
        if path.is_file():
            with path.open("rb") as data:
                value = hashlib.file_digest(data, "sha256").hexdigest()
            items.append((str(name), value, path.stat().st_mode))
        else:
            items.append((str(name), None))
    return digest(items)


def sources(root, command, folders, uses):
    names = subprocess.check_output(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
                                    cwd=root).split(b"\0")
    wanted = {command[i+1] for i, arg in enumerate(command) if arg == "-p"}
    precise = wanted and wanted <= set(folders) and "--workspace" not in command
    if precise:
        while True:
            expanded = wanted.union(*(uses[name] for name in wanted))
            if expanded == wanted:
                break
            wanted = expanded
    skip = tuple(folder + "/" for key, folder in folders.items() if precise and key not in wanted)
    for raw in names:
        name = os.fsdecode(raw)
        if not name or name.startswith(("docs/", ".github/")):
            continue
        if name.startswith(skip) and not name.endswith(("Cargo.toml", "/coldplate-ui/ui/icons.slint",
                                                        "/coldplate-ui/src/firmware.rs")):
            continue
        if name.startswith("tools/") and name not in ("tools/dev", "tools/cargo-slots.py", "tools/cargo_cache.py",
                                                        "tools/check-changed.py", "tools/verify/proof.py",
                                                        "tools/telemetry/worker.js"):
            continue
        yield name


@lru_cache
def environment(nightly=False):
    prefix = ["tools/dev"]
    toolchain = ["rustup", "run", "nightly"] if nightly else []
    versions = []
    for cmd in ([*toolchain, "rustc", "-vV"], [*toolchain, "cargo", "-V"], ["rpm", "-qa"]):
        data = subprocess.check_output([*prefix, *cmd], cwd=ROOT, timeout=60)
        versions.append(sorted(data.decode().splitlines()))
    cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    config = [folder / name for folder in (cargo, ROOT / ".cargo") for name in ("config", "config.toml")]
    if nightly:
        versions.append(subprocess.check_output(["tools/dev", *toolchain, "cargo", "fuzz", "--version"],
                                               cwd=ROOT, text=True, timeout=90))
    else:
        versions.append(subprocess.check_output(["tools/dev", "clippy-driver", "-V"], cwd=ROOT, text=True, timeout=30))
    settings = {k: v for k, v in os.environ.items() if k.startswith(
        ("CARGO_", "RUST", "COLDPLATE_", "PKG_CONFIG", "SLINT_", "LD_", "CC", "CXX", "LANG", "LC_", "TZ"))}
    return digest([platform.platform(), platform.machine(), sys.version, versions, settings,
                   fingerprint(ROOT, config)])


def key(command, folders, uses, machine, extra=()):
    files = fingerprint(ROOT, [*sources(ROOT, command, folders, uses), *extra])
    return digest([command, files, machine])


def cached(folder, command, identify, action, fresh=False):
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    token = identify()
    with (folder / (token + ".lock")).open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if token != identify():
            raise RuntimeError("verification inputs changed while waiting")
        database = sqlite3.connect(folder / "checks.sqlite", timeout=30)
        try:
            database.execute("CREATE TABLE IF NOT EXISTS runs (key TEXT, verified REAL, command TEXT, seconds REAL, code INTEGER)")
            database.execute("CREATE INDEX IF NOT EXISTS by_input ON runs(key)")
            database.execute("CREATE TABLE IF NOT EXISTS hits (key TEXT, at REAL, seconds REAL)")
            prior = database.execute("SELECT code, seconds FROM runs WHERE key=? ORDER BY rowid DESC LIMIT 1", (token,)).fetchone()
            if prior and prior[0] == 0 and not fresh:
                with database:
                    database.execute("INSERT INTO hits VALUES(?,?,?)", (token, time.time(), prior[1]))
                print("Reused verified inputs", token[:12], flush=True)
                return 0
            start = time.monotonic()
            with database:
                run = database.execute("INSERT INTO runs VALUES(?,?,?,NULL,NULL)",
                                       (token, time.time(), json.dumps(command))).lastrowid
            status = action()
            if token != identify():
                raise RuntimeError("verification inputs changed during the run")
            with database:
                database.execute("UPDATE runs SET seconds=?,code=? WHERE rowid=?", (time.monotonic()-start, status, run))
            return status
        finally:
            database.close()


def run(command, folders, uses, fresh=False):
    def execute():
        return subprocess.run(command, cwd=ROOT).returncode

    if (command[:2] != ["tools/dev", "cargo"] or command[2] not in ("test", "clippy")
            or os.environ.get("CI") or not (ROOT / ".git").is_file()):
        return execute()
    folder = home()
    if folder is None:
        return execute()
    try:
        machine = environment()
    except (OSError, subprocess.SubprocessError):
        print("Toolchain unavailable for reuse. Running the check.", flush=True)
        return execute()
    return cached(folder, command, lambda: key(command, folders, uses, machine), execute, fresh)


def metrics(folder):
    path = folder / "checks.sqlite"
    if not path.is_file():
        return {}
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as database:
        counts = database.execute("""
            SELECT count(*), count(*) FILTER (WHERE code != 0),
                   count(*) FILTER (WHERE code IS NULL), sum(seconds)
            FROM runs
        """).fetchone()
        hits = database.execute("SELECT count(*), sum(seconds) FROM hits").fetchone() if database.execute(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='hits'").fetchone() else (0, None)
        repeats = database.execute("""
            SELECT count(*), sum(seconds) FROM
              (SELECT seconds, code, lag(code) OVER (PARTITION BY key ORDER BY rowid) AS previous FROM runs)
            WHERE code=0 AND previous=0
        """).fetchone()
    return dict(attempts=counts[0], failures=counts[1], unfinished=counts[2], elapsed_seconds=counts[3],
                reused=hits[0], prior_seconds=hits[1], repeated_passes=repeats[0], repeated_seconds=repeats[1])
