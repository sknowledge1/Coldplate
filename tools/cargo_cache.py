import fcntl
import hashlib
import os
import subprocess
import tomllib
from contextlib import ExitStack
from pathlib import Path
from tempfile import TemporaryDirectory

DEBUG = "CARGO_PROFILE_DEV_DEBUG"
FULL = "full"
REDUCED = "line-tables-only"
KINDS = {
    "": FULL, "2": FULL, "true": FULL, "full": FULL,
    "0": "none", "false": "none", "none": "none",
    "1": "limited", "limited": "limited",
    REDUCED: REDUCED, "line-directives-only": "line-directives-only",
}
MARK = ".coldplate-debug"
MIXED = "mixed"
UNKNOWN = "unknown"


def flavour(root, environ=None):
    environ = os.environ if environ is None else environ
    value = environ.get(DEBUG, "")
    if not value and environ.get("COLDPLATE_CARGO_LEAN", "0") == "1":
        value = "0"
    if not value:
        try:
            head = subprocess.run(["git", "-C", str(root), "symbolic-ref", "--quiet", "--short", "HEAD"],
                                  capture_output=True, text=True)
        except OSError:
            head = None
        if head and head.returncode == 0 and head.stdout.startswith("roadmap/"):
            value = REDUCED
    return KINDS.get(value, UNKNOWN)


def key(root, kind=FULL):
    digest = hashlib.sha256()
    for name in ("Cargo.lock", "rust-toolchain.toml"):
        digest.update((root / name).read_bytes())
    if kind != FULL:
        digest.update(b"\0debug=" + kind.encode())
    return digest.hexdigest()


def slot(cache, kind=FULL):
    return cache / ("current" if kind == FULL else "current-" + kind)


def first(debug):
    mark = debug / MARK
    return mark.read_text() if mark.is_file() else FULL


def note(root, kind, new=False):
    debug = root / "target/debug"
    if first(debug) == kind or not (new or (root / "target").is_dir()):
        return
    value = MIXED if kind == UNKNOWN or (debug / "build").is_dir() else kind
    if value == FULL:
        (debug / MARK).unlink(missing_ok=True)
    else:
        debug.mkdir(parents=True, exist_ok=True)
        (debug / MARK).write_text(value)


def copy(paths, destination):
    destination.mkdir(parents=True)
    subprocess.run(["cp", "-a", "--reflink=always", "--", *paths, destination], check=True)


def publish(root, cache, kind=None):
    debug = root / "target/debug"
    found = first(debug)
    if kind == UNKNOWN:
        raise ValueError(f"unknown {DEBUG}, dependencies not saved")
    if kind is not None and found != kind:
        raise ValueError(f"target/debug is not known to hold only builds with the debug setting {kind}, "
                         "dependencies not saved. Remove target/ and build again to save them")
    kind = kind or FULL
    packages = tomllib.loads((root / "Cargo.lock").read_text())["package"]
    registry = {p["name"] for p in packages if p.get("source", "").startswith("registry+")}
    registry -= {p["name"] for p in packages if "source" not in p}
    with (debug / ".cargo-build-lock").open("r") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        paths = [p for p in (debug / "build").iterdir() if p.name in registry and p.is_dir() and not p.is_symlink()]
        if not paths:
            raise ValueError("no compiled registry dependencies in target/debug/build")
        cache.mkdir(mode=0o700, parents=True, exist_ok=True)
        with TemporaryDirectory(dir=cache) as temporary:
            stage = Path(temporary)
            copy(paths, stage / "new/build")
            (stage / "new/key").write_text(key(root, kind))
            with (cache / "lock").open("a") as gate:
                fcntl.flock(gate, fcntl.LOCK_EX)
                current = slot(cache, kind)
                if current.exists():
                    if current.is_symlink() or not (current / "key").is_file():
                        raise ValueError("refusing to replace an unknown cache directory")
                    current.rename(stage / "old")
                (stage / "new").rename(current)
    return len(paths)


def seed(root, cache, kind=None, live=False):
    kind = kind or FULL
    debug = root / ("target/live/debug" if live else "target/debug")
    shared = (cache / "lock").exists()
    if kind == UNKNOWN or debug.exists() or (kind == FULL and not shared):
        return False
    with ExitStack() as stack:
        found = False
        if shared:
            gate = stack.enter_context((cache / "lock").open("r"))
            fcntl.flock(gate, fcntl.LOCK_SH)
            current = slot(cache, kind)
            found = (current / "key").is_file() and (current / "key").read_text() == key(root, kind)
        if kind == FULL and not found:
            return False
        with TemporaryDirectory(dir=root) as temporary:
            stage = Path(temporary) / "debug"
            if found:
                copy([current / "build"], stage)
            else:
                stage.mkdir()
            if kind != FULL:
                (stage / MARK).write_text(kind)
            debug.parent.mkdir(parents=True, exist_ok=True)
            if debug.exists():
                return False
            stage.rename(debug)
    return found


def wrapper_test(temporary):
    import shutil

    tools = Path(__file__).resolve().parent
    root = temporary / "tree"
    (root / "tools").mkdir(parents=True)
    for name in ("dev", "cargo-slots.py", "cargo_cache.py"):
        shutil.copy2(tools / name, root / "tools" / name)
    programs = temporary / "bin"
    programs.mkdir()
    (programs / "distrobox").write_text(
        '#!/bin/sh\nif [ -n "$SHOW" ]; then shift 8; echo "$SLINT_LIVE_PREVIEW|$CARGO_TARGET_DIR|$*"; else\n'
        'printf "%s %s" "${CARGO_PROFILE_DEV_DEBUG-unset}" "${CARGO_INCREMENTAL-unset}"; fi\n'
    )
    (programs / "distrobox").chmod(0o755)
    clean = {k: v for k, v in os.environ.items()
             if not k.startswith(("GIT_", "CARGO_", "COLDPLATE_"))}
    clean["PATH"] = f"{programs}{os.pathsep}{clean['PATH']}"

    def git(*args):
        subprocess.run(["git", "-C", str(root), "-c", "user.name=test", "-c", "user.email=test@example.invalid",
                        "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args],
                       check=True, env=clean, capture_output=True)

    git("init", "--quiet", "--initial-branch", "work")
    git("add", "tools")
    git("commit", "--quiet", "--message", "test")
    cases = [
        ("work", {}, "unset unset", FULL),
        ("work", {"COLDPLATE_CARGO_LEAN": "1"}, "0 unset", "none"),
        ("roadmap/phase", {}, "line-tables-only 0", REDUCED),
        ("roadmap/phase", {"CARGO_INCREMENTAL": "1"}, "line-tables-only 1", REDUCED),
        ("roadmap/phase", {DEBUG: "2"}, "2 0", FULL),
        ("roadmap/phase", {"COLDPLATE_CARGO_LEAN": "1"}, "0 0", "none"),
        ("--detach", {}, "unset unset", FULL),
    ]
    for branch, extra, exported, kind in cases:
        git("checkout", "--quiet", *(["--detach"] if branch == "--detach" else ["-B", branch]))
        environ = dict(clean, **extra)
        got = subprocess.run([str(root / "tools/dev"), "cargo", "build"], env=environ,
                             capture_output=True, text=True, check=True).stdout
        if got != exported or flavour(root, environ) != kind:
            raise SystemExit(f"wrong debug setting on {branch} with {extra}: {got!r}, {flavour(root, environ)}")
    if flavour(root, dict(clean, **{DEBUG: "everything"})) != UNKNOWN:
        raise SystemExit("accepted an unknown debug setting")

    def dev(line, **extra):
        return subprocess.run([str(root / "tools/dev"), *line.split()], capture_output=True, text=True,
                              env=dict(clean, SHOW="1", **extra))

    def live(line, **extra):
        return dev(line, COLDPLATE_CARGO_LIVE="1", **extra)

    for line, expected in [
        ("cargo clippy --locked -p coldplate-ui -- -D warnings",
         f"1|{root}/target/live|cargo clippy --features slint/live-preview --locked -p coldplate-ui -- -D warnings"),
        ("env A=1 cargo +1.95 run -p coldplate-ui -- --demo",
         f"1|{root}/target/live|env A=1 cargo +1.95 run --features slint/live-preview -p coldplate-ui -- --demo"),
        ("cargo test -p coldplate-engine", "||cargo test -p coldplate-engine"),
        ("cargo fmt --check", "||cargo fmt --check"),
    ]:
        if live(line).stdout.strip() != expected:
            raise SystemExit(f"wrong live preview command for {line}: {live(line)}")
    for line, extra in [("cargo build --release", {}), ("cargo build -r", {}), ("cargo build -rq", {}), ("cargo build --profile bench", {}),
                        ("cargo build --target-dir elsewhere", {}), ("cargo build", {"CARGO_TARGET_DIR": "elsewhere"})]:
        if live(line, **extra).returncode != 2:
            raise SystemExit(f"accepted live preview for {line} with {extra}")
    for line, extra, expected in [
        ("cargo build -p coldplate-ui", {}, True),
        ("cargo clippy --locked --all-targets --package=coldplate-views -- -D warnings", {}, True),
        ("cargo run -p coldplate-ui -- --demo", {}, True),
        ("cargo build -p coldplate-ui", {"COLDPLATE_CARGO_LIVE": "0"}, False),
        ("cargo build -p coldplate-ui", {"CARGO_TARGET_DIR": "elsewhere"}, False),
        ("cargo build --release -p coldplate-ui", {}, False),
        ("cargo build -rq -p coldplate-ui", {}, False),
        ("cargo build -qr -p coldplate-ui", {}, False),
        ("cargo build -q -p coldplate-ui", {}, True),
        ("cargo build -p coldplate-ui --config build.target-dir='elsewhere'", {}, False),
        ("cargo --config=build.target-dir='elsewhere' build -p coldplate-ui", {}, False),
        ("cargo build --workspace", {}, False),
        ("cargo test --workspace --exclude coldplate-ui", {}, False),
        ("cargo clippy -p coldplate-engine -- -p coldplate-ui", {}, False),
        ("cargo fmt --check -p coldplate-ui", {}, False),
    ]:
        shown = dev(line, **extra)
        if shown.stdout.startswith(f"1|{root}/target/live|") != expected or ("live preview" in shown.stderr) != expected:
            raise SystemExit(f"wrong default for {line} with {extra}: {shown}")

    def build(branch, *command, built=True, keep=False, **extra):
        git("checkout", "--quiet", "-B", branch)
        if not keep:
            shutil.rmtree(root / "target", ignore_errors=True)
        if built:
            (root / "target/debug/build").mkdir(parents=True, exist_ok=True)
        subprocess.run([str(root / "tools/dev"), *(command or ("cargo", "build"))], env=dict(clean, **extra),
                       capture_output=True, text=True, check=True)
        return first(root / "target/debug")

    if build("work") != FULL or build("roadmap/phase", **{DEBUG: "2"}) != FULL:
        raise SystemExit("marked a full debug build")
    if build("roadmap/phase", CARGO_TARGET_DIR=str(temporary / "elsewhere")) != FULL:
        raise SystemExit("marked a build that went elsewhere")
    if build("work", "cargo", "build", "--release", COLDPLATE_CARGO_LEAN="1") != FULL:
        raise SystemExit("marked a release build")
    if build("work", "cargo", "metadata", COLDPLATE_CARGO_LEAN="1") != FULL:
        raise SystemExit("marked a command that builds nothing")
    if build("roadmap/phase") != MIXED or build("work", COLDPLATE_CARGO_LEAN="1") != MIXED:
        raise SystemExit("missed a second debug setting in one tree")
    if build("roadmap/phase", CARGO_TARGET_DIR="target", **{DEBUG: "everything"}) != MIXED:
        raise SystemExit("missed an unknown debug setting in this tree")
    if build("roadmap/phase", "cargo", "metadata", built=False) != FULL or (root / "target").exists():
        raise SystemExit("kept a new tree from reusing dependencies")
    if build("roadmap/phase", "env", "A=1", "timeout", "60", "cargo", "+nightly", "test", built=False) != REDUCED:
        raise SystemExit("lost the debug setting of a first build")
    if build("roadmap/phase", keep=True, **{DEBUG: "2"}) != MIXED or build("work", keep=True) != MIXED:
        raise SystemExit("missed a second debug setting after a recorded one")
    if build("work", "timeout", "60", "cargo", "test", built=False, COLDPLATE_CARGO_LEAN="1") != "none":
        raise SystemExit("lost the debug setting of a first lean build")
    if build("work", keep=True) != MIXED:
        raise SystemExit("missed a full debug build after a lean one")


def self_test():
    with TemporaryDirectory() as temporary:
        root = Path(temporary)
        cache = root / "cache"
        source, other = root / "source", root / "other"
        for tree in (source, other):
            tree.mkdir()
            (tree / "rust-toolchain.toml").write_text("test")
            (tree / "Cargo.lock").write_text(
                'package = [{name="dep", source="registry+test"}, {name="app"}]'
            )
        debug = source / "target/debug"
        for name in ("dep", "app", "old"):
            folder = debug / "build" / name
            folder.mkdir(parents=True)
            (folder / "artifact").write_text(name)
        with (debug / ".cargo-build-lock").open("w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            try:
                publish(source, cache, FULL)
            except BlockingIOError:
                pass
            else:
                raise SystemExit("published an active build")
        from unittest.mock import patch
        import shutil

        def clone(paths, destination):
            for path in paths:
                shutil.copytree(path, destination / path.name)

        legacy = hashlib.sha256(b"".join((source / n).read_bytes() for n in ("Cargo.lock", "rust-toolchain.toml")))
        if key(source) != legacy.hexdigest() or key(source, REDUCED) == key(source):
            raise SystemExit("wrong cache keys")
        with patch(__name__ + ".copy", clone):
            publish(source, cache, FULL)
            publish(source, cache, FULL)
            (other / "rust-toolchain.toml").write_text("changed")
            if seed(other, cache, FULL):
                raise SystemExit("seeded a different toolchain")
            (other / "rust-toolchain.toml").write_text("test")
            if seed(other, cache, REDUCED) or (other / "target/debug/build").exists():
                raise SystemExit("seeded another debug setting")
            if first(other / "target/debug") != REDUCED:
                raise SystemExit("lost the debug setting of a new tree")
            shutil.rmtree(other / "target")
            if not seed(other, cache, FULL) or seed(other, cache, FULL):
                raise SystemExit("failed to seed a new tree exactly once")
            if not seed(other, cache, FULL, live=True) or seed(other, cache, FULL, live=True):
                raise SystemExit("failed to seed the live preview folder exactly once")
            shutil.rmtree(other / "target/debug")
            if not (other / "target/live/debug/build/dep").is_dir() or not seed(other, cache, FULL):
                raise SystemExit("a live preview build kept a tree from reusing dependencies")
            built = other / "target/debug/build"
            if list(built.iterdir()) != [built / "dep"] or (built / "dep/artifact").read_text() != "dep":
                raise SystemExit("wrong dependencies in seed")
            if (other / "target/debug" / MARK).exists() or sorted(p.name for p in cache.iterdir()) != ["current", "lock"]:
                raise SystemExit("changed the default cache layout")
            try:
                publish(source, cache, REDUCED)
            except ValueError:
                pass
            else:
                raise SystemExit("saved full debug dependencies as reduced ones")
            lean = root / "lean"
            shutil.copytree(other, lean, ignore=shutil.ignore_patterns("target"))
            if seed(lean, cache, REDUCED):
                raise SystemExit("seeded before the reduced dependencies were saved")
            folder = lean / "target/debug/build/dep"
            folder.mkdir(parents=True)
            (folder / "artifact").write_text("reduced")
            (lean / "target/debug/.cargo-build-lock").write_text("")
            try:
                publish(lean, cache, FULL)
            except ValueError:
                pass
            else:
                raise SystemExit("saved reduced dependencies as full debug ones")
            publish(lean, cache, REDUCED)
            before = (cache / "current/key").read_text(), (cache / "current/build/dep/artifact").read_text()
            if before != (key(source), "dep") or (slot(cache, REDUCED) / "key").read_text() != key(lean, REDUCED):
                raise SystemExit("mixed the caches of two debug settings")
            note(lean, REDUCED)
            publish(lean, cache, REDUCED)
            note(lean, FULL)
            for kind in (REDUCED, FULL):
                try:
                    publish(lean, cache, kind)
                except ValueError:
                    continue
                raise SystemExit("saved a tree built with two debug settings")
            publish(lean, root / "plain")
            if (root / "plain/current/build/dep/artifact").read_text() != "reduced":
                raise SystemExit("changed saving for a caller that names no debug setting")
            late = root / "late"
            shutil.copytree(other, late, ignore=shutil.ignore_patterns("target"))
            note(late, REDUCED)
            note(late, UNKNOWN)
            if (late / "target").exists():
                raise SystemExit("kept a new tree from reusing dependencies")
            (late / "target").mkdir()
            note(late, REDUCED)
            if first(late / "target/debug") != REDUCED:
                raise SystemExit("lost the debug setting of a tree without a debug build")
            note(late, FULL)
            if (late / "target/debug" / MARK).exists():
                raise SystemExit("kept the debug setting of a tree that built nothing with it")
            note(late, UNKNOWN)
            if first(late / "target/debug") != MIXED:
                raise SystemExit("took an unknown debug setting for a known one")
            for kind, artifact in ((REDUCED, "reduced"), (FULL, "dep")):
                fresh = root / ("fresh-" + kind)
                shutil.copytree(other, fresh, ignore=shutil.ignore_patterns("target"))
                if not seed(fresh, cache, kind) or (fresh / "target/debug/build/dep/artifact").read_text() != artifact:
                    raise SystemExit(f"wrong dependencies for {kind}")
                if first(fresh / "target/debug") != kind:
                    raise SystemExit(f"wrong debug setting recorded for {kind}")
            for name, kind in (("lean", "none"), ("unknown", UNKNOWN)):
                fresh = root / ("fresh-" + name)
                shutil.copytree(other, fresh, ignore=shutil.ignore_patterns("target"))
                if seed(fresh, cache, kind) or (fresh / "target/debug/build").exists():
                    raise SystemExit(f"seeded a {name} build from another debug setting")
            if (root / "fresh-unknown/target").exists():
                raise SystemExit("prepared a tree for an unknown debug setting")
        wrapper_test(root / "wrapper")
    print("Cargo dependency snapshot, lock, selection, debug settings and reuse: fine")
