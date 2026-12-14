import fcntl
import hashlib
import subprocess
import tomllib
from pathlib import Path
from tempfile import TemporaryDirectory


def key(root):
    digest = hashlib.sha256()
    for name in ("Cargo.lock", "rust-toolchain.toml"):
        digest.update((root / name).read_bytes())
    return digest.hexdigest()


def copy(paths, destination):
    destination.mkdir(parents=True)
    subprocess.run(["cp", "-a", "--reflink=always", "--", *paths, destination], check=True)


def publish(root, cache):
    debug = root / "target/debug"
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
            (stage / "new/key").write_text(key(root))
            with (cache / "lock").open("a") as gate:
                fcntl.flock(gate, fcntl.LOCK_EX)
                current = cache / "current"
                if current.exists():
                    if current.is_symlink() or not (current / "key").is_file():
                        raise ValueError("refusing to replace an unknown cache directory")
                    current.rename(stage / "old")
                (stage / "new").rename(current)
    return len(paths)


def seed(root, cache):
    target = root / "target"
    if target.exists() or not (cache / "lock").exists():
        return False
    with (cache / "lock").open("r") as gate:
        fcntl.flock(gate, fcntl.LOCK_SH)
        current = cache / "current"
        if not (current / "key").is_file() or (current / "key").read_text() != key(root):
            return False
        with TemporaryDirectory(dir=root) as temporary:
            stage = Path(temporary) / "target"
            copy([current / "build"], stage / "debug")
            if target.exists():
                return False
            stage.rename(target)
    return True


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
            if seed(other, cache):
                raise SystemExit("seeded a different toolchain")
            (other / "rust-toolchain.toml").write_text("test")
            if not seed(other, cache) or seed(other, cache):
                raise SystemExit("failed to seed a new tree exactly once")
            built = other / "target/debug/build"
            if list(built.iterdir()) != [built / "dep"] or (built / "dep/artifact").read_text() != "dep":
                raise SystemExit("wrong dependencies in seed")
    print("Cargo dependency snapshot, lock, selection and reuse: fine")
