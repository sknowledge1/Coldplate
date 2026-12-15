import argparse
import ctypes
import hashlib
import os
import select
import stat
import sys
import tempfile
import time
from pathlib import Path

import acceleration

LIMIT = 2 * 1024**3
CHUNK = 16 * 1024**2


def identity(file):
    info = os.fstat(file.fileno())
    if not stat.S_ISREG(info.st_mode):
        raise ValueError("Expected a regular build artifact")
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


def open_artifact(path):
    return open(path, "rb", opener=lambda name, flags: os.open(name, flags | os.O_NOFOLLOW | os.O_NONBLOCK))


class Snapshot:
    def __init__(self, session, source):
        self.session = session
        self.source = source
        self.chunks = []
        digest = hashlib.sha256()
        with open_artifact(source) as file:
            self.original = identity(file)
            self.size = self.original[2]
            self.mode = os.fstat(file.fileno()).st_mode & 0o777
            if not 0 < self.size <= LIMIT:
                raise ValueError("Expected between one byte and 2 GiB")
            for offset in range(0, self.size, CHUNK):
                data = file.read(min(self.size - offset, CHUNK))
                if len(data) != min(self.size - offset, CHUNK):
                    raise RuntimeError("Artifact shortened while taking the snapshot")
                digest.update(data)
                if session.card:
                    try:
                        session.check()
                        buffer = session.card.upload(data, session.stack)
                        self.chunks.append((buffer, len(data)))
                    except acceleration.UNAVAILABLE as error:
                        session.disable(error)
            if identity(file) != self.original:
                raise RuntimeError("Artifact changed while taking the snapshot")
        self.digest = digest.hexdigest()

    def write_gpu(self, file):
        session = self.session
        block = (ctypes.c_ubyte * min(self.size, CHUNK))()
        for buffer, length in self.chunks:
            session.check()
            if length != len(block):
                block = (ctypes.c_ubyte * length)()
            session.card.read(buffer, block)
            file.write(block)

    def write_disk(self, file):
        with open_artifact(self.source) as source:
            if identity(source) != self.original:
                raise RuntimeError("Original artifact changed")
            for offset in range(0, self.size, CHUNK):
                file.write(source.read(min(self.size - offset, CHUNK)))

    def verified(self, file):
        file.flush()
        if os.fstat(file.fileno()).st_size != self.size:
            return False
        file.seek(0)
        return hashlib.file_digest(file, "sha256").hexdigest() == self.digest

    def restore(self, target):
        if os.path.lexists(target):
            raise FileExistsError(f"Refusing to replace {target}")
        with tempfile.NamedTemporaryFile(dir=target.parent, prefix=".restore-") as file:
            if self.session.card:
                try:
                    self.write_gpu(file)
                    if not self.verified(file):
                        raise RuntimeError("VRAM restore failed SHA-256 verification")
                except acceleration.UNAVAILABLE as error:
                    self.session.disable(error)
            if not self.session.card:
                file.seek(0)
                file.truncate()
                self.write_disk(file)
                if not self.verified(file):
                    raise RuntimeError("Disk restore failed SHA-256 verification")
            os.fchmod(file.fileno(), self.mode)
            os.utime(file.fileno(), ns=(self.original[3], self.original[3]))
            os.link(file.name, target)
        return "VRAM" if self.session.card else "disk"


def requests(session):
    stream = sys.stdin.buffer
    deadline = time.monotonic() + 60
    pending = b""
    while time.monotonic() < deadline:
        if session.card:
            try:
                session.check()
            except acceleration.UNAVAILABLE as error:
                session.disable(error)
        if not select.select([stream], [], [], 1)[0]:
            continue
        block = os.read(stream.fileno(), 4096)
        if not block:
            if pending:
                yield Path(os.fsdecode(pending))
            return
        lines = (pending + block).split(b"\n")
        pending = lines.pop()
        if len(pending) > 4096:
            raise ValueError("Destination path too long")
        for line in lines:
            if line:
                yield Path(os.fsdecode(line))
                deadline = time.monotonic() + 60
    raise RuntimeError("Restore session expired after 60 idle seconds")


def main():
    parser = argparse.ArgumentParser(
        description="Snapshot one trusted build artifact and restore verified copies"
    )
    parser.add_argument("source", type=Path)
    parser.add_argument("--to", type=Path, action="append", default=[], help="New file to create, repeatable")
    parser.add_argument("--stdin", action="store_true", help="Also read destination paths, one per line")
    parser.add_argument("--backend", choices=("auto", "gpu", "cpu"), default="auto")
    args = parser.parse_args()
    if not args.to and not args.stdin:
        parser.error("Supply --to or --stdin")
    with acceleration.Session(args.backend) as session:
        snapshot = Snapshot(session, args.source)
        print(f"Snapshot {snapshot.size} bytes, SHA-256 {snapshot.digest}", flush=True)
        for batch in (args.to, requests(session) if args.stdin else []):
            for target in batch:
                backend = snapshot.restore(target)
                reason = f" ({session.reason})" if session.reason else ""
                print(f"Verified {target} from {backend}{reason}", flush=True)


if __name__ == "__main__":
    try:
        main()
    except acceleration.UNAVAILABLE as error:
        sys.exit(f"Restore failed: {error}")
