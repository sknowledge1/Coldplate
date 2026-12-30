import fcntl
import hashlib
import subprocess
import tomllib
from contextlib import ExitStack
from pathlib import Path
from tempfile import TemporaryDirectory

SLOT = "current-line-tables-only"
LIVE_SLOT = "live-line-tables-only"
MARK = ".coldplate-debug"


def key(root):
    digest = hashlib.sha256()
    for name in ("Cargo.lock", "rust-toolchain.toml"):
        digest.update((root / name).read_bytes())
    digest.update(b"\0debug=line-tables-only")
    return digest.hexdigest()


def copy(paths, destination):
    destination.mkdir(parents=True)
    subprocess.run(["cp", "-a", "--reflink=always", "--", *paths, destination], check=True)


def publish(root, cache, live=False):
    debug = root / ("target/live/debug" if live else "target/debug")
    if not (debug / MARK).is_file() or (debug / MARK).read_text() != "line-tables-only":
        raise ValueError(f"{debug.relative_to(root)} may hold builds with other debug information. "
                         "Build in a fresh folder before saving dependencies")
    packages = tomllib.loads((root / "Cargo.lock").read_text())["package"]
    registry = {p["name"] for p in packages if p.get("source", "").startswith("registry+")}
    registry -= {p["name"] for p in packages if "source" not in p}
    with (debug / ".cargo-build-lock").open("r") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        paths = [p for p in (debug / "build").iterdir() if p.name in registry and p.is_dir() and not p.is_symlink()]
        if not paths:
            raise ValueError(f"no compiled registry dependencies in {debug.relative_to(root)}/build")
        cache.mkdir(mode=0o700, parents=True, exist_ok=True)
        with TemporaryDirectory(dir=cache) as temporary:
            stage = Path(temporary)
            copy(paths, stage / "new/build")
            (stage / "new/key").write_text(key(root))
            with (cache / "lock").open("a") as gate:
                fcntl.flock(gate, fcntl.LOCK_EX)
                current = cache / (LIVE_SLOT if live else SLOT)
                if current.exists():
                    if current.is_symlink() or not (current / "key").is_file():
                        raise ValueError("refusing to replace an unknown cache directory")
                    current.rename(stage / "old")
                (stage / "new").rename(current)
    return len(paths)


def seed(root, cache, live=False):
    debug = root / ("target/live/debug" if live else "target/debug")
    if debug.exists():
        return False
    with ExitStack() as stack:
        found = False
        if (cache / "lock").exists():
            gate = stack.enter_context((cache / "lock").open("r"))
            fcntl.flock(gate, fcntl.LOCK_SH)
            expected = key(root)
            # A full build lacks some preview dependencies but supplies the common ones.
            for name in ((LIVE_SLOT, SLOT) if live else (SLOT,)):
                current = cache / name
                if (current / "key").is_file() and (current / "key").read_text() == expected:
                    found = True
                    break
        with TemporaryDirectory(dir=root) as temporary:
            stage = Path(temporary) / "debug"
            if found:
                copy([current / "build"], stage)
            else:
                stage.mkdir()
            (stage / MARK).write_text("line-tables-only")
            debug.parent.mkdir(parents=True, exist_ok=True)
            if debug.exists():
                return False
            stage.rename(debug)
    return found


def wrapper_test(temporary):
    import os
    import shutil

    tools = Path(__file__).resolve().parent
    root = temporary / "tree"
    (root / "tools").mkdir(parents=True)
    for name in ("dev", "cargo-slots.py", "cargo_cache.py"):
        shutil.copy2(tools / name, root / "tools" / name)
    programs = temporary / "bin"
    programs.mkdir()
    (programs / "distrobox").write_text(
        '#!/bin/sh\nshift 8\n'
        'echo "$SLINT_LIVE_PREVIEW|$CARGO_TARGET_DIR|${CARGO_PROFILE_DEV_DEBUG-}|${CARGO_INCREMENTAL-}|$*"\n'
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
    def dev(line, **extra):
        return subprocess.run([str(root / "tools/dev"), *line.split()], capture_output=True, text=True,
                              env=dict(clean, **extra))

    def live(line, **extra):
        return dev(line, COLDPLATE_CARGO_LIVE="1", **extra)

    for line, expected in [
        ("cargo clippy --locked -p coldplate-ui -- -D warnings",
         "1|target/live|||cargo clippy --features slint/live-preview --locked -p coldplate-ui -- -D warnings"),
        ("env A=1 cargo +1.95 run -p coldplate-ui -- --demo",
         "1|target/live|||env A=1 cargo +1.95 run --features slint/live-preview -p coldplate-ui -- --demo"),
        ("cargo test -p coldplate-engine", "||||cargo test -p coldplate-engine"),
        ("cargo fmt --check", "||||cargo fmt --check"),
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
        ("cargo b --locked --bin coldplate", {}, True),
        ("cargo run --bin=coldplate -- --demo", {}, True),
        ("cargo c --manifest-path crates/coldplate-ui/Cargo.toml", {}, True),
        ("cargo clippy --manifest-path=./crates/coldplate-views/Cargo.toml", {}, True),
        ("cargo build --bin coldplated", {}, False),
        ("cargo build --bin coldplatectl", {}, False),
        ("cargo build --bin coldplate", {"COLDPLATE_CARGO_LIVE": "0"}, False),
        ("cargo build --bin coldplate", {"CARGO_BUILD_BUILD_DIR": "elsewhere"}, False),
        ("cargo build --release --bin coldplate", {}, False),
        ("cargo run --bin coldplate --profile release", {}, False),
        ("cargo build --bin coldplate --target-dir elsewhere", {}, False),
        ("cargo test --workspace -p coldplate-views", {}, False),
        ("cargo check --all --bin coldplate", {}, False),
        ("cargo clippy -- -D warnings --bin coldplate", {}, False),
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
        if shown.stdout.startswith("1|target/live|") != expected or ("live preview" in shown.stderr) != expected:
            raise SystemExit(f"wrong default for {line} with {extra}: {shown}")

    for line, refused in [
        ("cargo test -p coldplate-ui", True),
        ("cargo test --locked --package=coldplate-ui -- --nocapture", True),
        ("cargo t -pcoldplate-ui", True),
        ("cargo test -p coldplate-ui -p coldplate-engine", False),
        ("cargo test -p coldplate-ui -pcoldplate-engine", False),
        ("cargo test -p coldplate-ui --bin coldplate --no-run", False),
        ("cargo test -p coldplate-ui --help", False),
        ("cargo test --workspace --exclude coldplate-ui", False),
    ]:
        if (dev(line).returncode == 2) != refused:
            raise SystemExit(f"wrong answer to {line}: {dev(line)}")

    cache = temporary / "locks/cargo-cache"
    cache.mkdir(parents=True)
    (cache / "lock").touch()
    (root / "tools/cargo-slots.py").write_text(
        "import os, sys\nif sys.argv[1] == '--window': sys.exit(1)\n"
        "if sys.argv[1].startswith('--'): print(sys.argv[1])\nelse: os.execvp(sys.argv[2], sys.argv[2:])\n"
    )
    for branch, line, extra, expected in [
        ("work", "cargo build", {}, "--seed\n||||cargo build"),
        ("work", "cargo build", {"CARGO_PROFILE_DEV_DEBUG": "2"}, "||2||cargo build"),
        ("work", "cargo build", {"COLDPLATE_CARGO_LEAN": "1"}, "||0||cargo build"),
        ("work", "cargo test", {"CARGO_PROFILE_TEST_DEBUG": "0"}, "||||cargo test"),
        ("work", "cargo build --config profile.dev.debug=2", {}, "||||cargo build --config profile.dev.debug=2"),
        ("work", "cargo +1.95 build", {}, "||||cargo +1.95 build"),
        ("work", "cargo t", {}, "--seed\n||||cargo t"),
        ("work", "cargo build --release", {}, "||||cargo build --release"),
        ("work", "cargo build", {"CARGO_TARGET_DIR": "other"}, "|other|||cargo build"),
        ("roadmap/phase", "cargo build", {}, "--seed\n|||0|cargo build"),
    ]:
        git("checkout", "--quiet", "-B", branch)
        shown = dev(line, COLDPLATE_CARGO_LOCKS=str(temporary / "locks"), **extra).stdout.strip()
        if shown != expected:
            raise SystemExit(f"wrong build on {branch} for {line} with {extra}: {shown!r}")
    mark = root / "target/debug" / MARK
    mark.parent.mkdir(parents=True)
    mark.write_text("line-tables-only")
    for line, extra, expected in [
        ("cargo build", {"CARGO_PROFILE_DEV_DEBUG": "line-tables-only"}, "line-tables-only"),
        ("cargo test", {"CARGO_PROFILE_DEV_DEBUG": "0", "CARGO_TARGET_DIR": "target/local-ci"}, "line-tables-only"),
        ("cargo deny check", {"CARGO_PROFILE_DEV_DEBUG": "0"}, "line-tables-only"),
        ("cargo build --release", {"CARGO_PROFILE_DEV_DEBUG": "0"}, "line-tables-only"),
        ("cargo build", {"CARGO_PROFILE_DEV_DEBUG": "2"}, "mixed\n"),
        ("cargo t", {"CARGO_PROFILE_DEV_DEBUG": "2"}, "mixed\n"),
        ("cargo +1.95 check", {}, "mixed\n"),
        ("cargo build", {"CARGO_PROFILE_DEV_DEBUG": "2", "CARGO_TARGET_DIR": "elsewhere",
                         "CARGO_BUILD_BUILD_DIR": str(root / "target")}, "mixed\n"),
    ]:
        mark.write_text("line-tables-only")
        dev(line, COLDPLATE_CARGO_LOCKS=str(temporary / "locks"), **extra)
        if mark.read_text() != expected:
            raise SystemExit(f"wrong mark after {line} with {extra}: {mark.read_text()!r}")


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
        (debug / ".cargo-build-lock").touch()
        for mark in (None, "mixed"):
            if mark:
                (debug / MARK).write_text(mark)
            try:
                publish(source, cache)
            except ValueError:
                pass
            else:
                raise SystemExit(f"published a tree marked {mark}")
        (debug / MARK).write_text("line-tables-only")
        with (debug / ".cargo-build-lock").open("r") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            try:
                publish(source, cache)
            except BlockingIOError:
                pass
            else:
                raise SystemExit("published an active build")
        from unittest.mock import patch
        import shutil

        def clone(paths, destination):
            for path in paths:
                shutil.copytree(path, destination / path.name)

        with patch(__name__ + ".copy", clone):
            publish(source, cache)
            publish(source, cache)
            (other / "rust-toolchain.toml").write_text("changed")
            if seed(other, cache) or (other / "target/debug/build").exists():
                raise SystemExit("seeded a different toolchain")
            if (other / "target/debug" / MARK).read_text() != "line-tables-only":
                raise SystemExit("a new tree cannot save its dependencies")
            shutil.rmtree(other / "target")
            (other / "rust-toolchain.toml").write_text("test")
            if not seed(other, cache) or seed(other, cache):
                raise SystemExit("failed to seed a new tree exactly once")
            if not seed(other, cache, live=True) or seed(other, cache, live=True):
                raise SystemExit("failed to seed the live preview folder exactly once")
            shutil.rmtree(other / "target/debug")
            if not (other / "target/live/debug/build/dep").is_dir() or not seed(other, cache):
                raise SystemExit("a live preview build kept a tree from reusing dependencies")
            built = other / "target/debug/build"
            if list(built.iterdir()) != [built / "dep"] or (built / "dep/artifact").read_text() != "dep":
                raise SystemExit("wrong dependencies in seed")
            if sorted(p.name for p in cache.iterdir()) != [SLOT, "lock"]:
                raise SystemExit("wrong cache layout")
            # A trusted preview has extra Slint dependencies. Only other previews use them.
            preview = other / "target/live/debug"
            (preview / ".cargo-build-lock").touch()
            (preview / "build/dep/artifact").write_text("preview")
            publish(other, cache, live=True)
            shutil.rmtree(other / "target")
            if not seed(other, cache, live=True) or (preview / "build/dep/artifact").read_text() != "preview":
                raise SystemExit("did not prefer the preview dependencies")
            if not seed(other, cache) or (built / "dep/artifact").read_text() != "dep":
                raise SystemExit("preview dependencies replaced the full build")
            shutil.rmtree(other / "target/live")
            (cache / LIVE_SLOT / "key").write_text("out of date")
            if not seed(other, cache, live=True) or (preview / "build/dep/artifact").read_text() != "dep":
                raise SystemExit("did not fall back to matching full dependencies")
        wrapper_test(root / "wrapper")
    print("Cargo dependency snapshot, lock, selection and reuse: fine")
