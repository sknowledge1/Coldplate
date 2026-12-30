#!/usr/bin/env python3
import fcntl
import fnmatch
import hashlib
import os
import re
import signal
import subprocess
import sys
import time
from pathlib import Path
from tempfile import NamedTemporaryFile

import cargo_cache

KIB_PER_GIB = 1024 * 1024
WINDOW = {"coldplate-ui", "coldplate-views", "coldplate-view-parts"}
WINDOW_GIB = 13
PARTS_GIB = 8
OTHER_GIB = 4
RESERVE_GIB = 2
HEAD_START = 3
NO_BUILD = {"--list", "about", "deny", "fetch", "metadata", "tree", "update"}
SMALL = NO_BUILD | {"fuzz"}
CHECKED = {"b", "build", "c", "check", "clippy"}
LAYER = """mount -o remount,bind,ro=recursive / && mount -t tmpfs tmpfs /mnt && mkdir /mnt/changes /mnt/work &&
mount -t overlay -o "lowerdir=$PWD,upperdir=/mnt/changes,workdir=/mnt/work,userxattr" overlay "$PWD" &&
cd "$PWD" && exec env --ignore-signal=XFSZ prlimit --fsize=0 timeout 10 "$@"
"""
ASIDE = ["unshare", "--map-root-user", "--mount", "sh", "-c", LAYER, "_"]
TARGETS = ("CARGO_BUILD_BUILD_DIR", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR")
COMPILERS = {"rustc", "clippy-driver", "rust-lld", "ld.lld", "ld"}


def setting(name, default, minimum):
    value = os.environ.get(name, str(default))
    if not value.isdecimal() or int(value) < minimum:
        raise ValueError(f"{name} must be an integer of at least {minimum}")
    return int(value)


def memory():
    fields = {}
    for line in Path("/proc/meminfo").read_text().splitlines():
        key, _, value = line.partition(":")
        if key in ("MemAvailable", "MemTotal"):
            fields[key] = int(value.split()[0])
    return fields["MemAvailable"], fields["MemTotal"]


def cpu_times(cpus):
    result = {}
    for line in Path("/proc/stat").read_text().splitlines():
        name, *fields = line.split()
        if name in cpus:
            ticks = list(map(int, fields[:8]))
            result[name] = (ticks[3], sum(ticks))
    return result


def idle_cpus(before, after):
    idle = 0.0
    for name in before.keys() & after.keys():
        first, start = before[name]
        last, end = after[name]
        if end > start:
            idle += max(0, min(1, (last - first) / (end - start)))
    return idle


def split_cargo(command):
    if "cargo" not in command:
        return command, []
    at = command.index("cargo") + 1
    at += "".join(command[at:at + 1]).startswith("+")
    return command[:at], command[at:]


def stays_inside(root, rest):
    folders = ["target", *(os.environ[name] for name in TARGETS if os.environ.get(name))]
    words = iter(rest[:rest.index("--")] if "--" in rest else rest)
    for word in words:
        name, equals, value = word.partition("=")
        if name in ("--config", "--artifact-dir") or word.startswith(("-C", "-Z")):
            return False
        if name in ("--target-dir", "--manifest-path"):
            path = Path(value if equals else next(words, ""))
            folders.append(path if name == "--target-dir" else path.parent / "target")
    return all((root / folder).resolve().is_relative_to(root) for folder in folders)


def fresh_check(command, root=Path(__file__).resolve().parents[1]):
    start, rest = split_cargo(command)
    if not rest or rest[0] not in CHECKED or "--fix" in rest or not stays_inside(root, rest):
        return None
    at = start.index("cargo")
    frozen = [] if "--frozen" in rest else ["--frozen"]
    return [*start[:at], *ASIDE, *start[at:], rest[0], *frozen, *rest[1:]]


def succeeds(command, folder=None):
    quiet = subprocess.DEVNULL
    try:
        return subprocess.run(command, cwd=folder, stdin=quiet, stdout=quiet, stderr=quiet).returncode == 0
    except OSError:
        return False


def is_fresh(command):
    check = fresh_check(command)
    if not check:
        return False
    if os.environ.get("COLDPLATE_CARGO_TIMING") != "1":
        return succeeds(check)
    try:
        result = subprocess.run(check, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                stderr=subprocess.PIPE)
    except OSError:
        print("tools/dev: finished-build probe unavailable", file=sys.stderr)
        return False
    if result.returncode:
        reason = next((hint for hint in (b"File too large", b"Read-only file system",
                                         b"Permission denied", b"Blocking waiting for file lock",
                                         b"Operation not permitted", b"No space left on device")
                       if hint in result.stderr), b"unknown")
        print(f"tools/dev: finished-build probe exited {result.returncode} ({reason.decode()})", file=sys.stderr)
    return result.returncode == 0


def compiles_window(command, live=False):
    if live or "cargo" not in command:
        return not live
    rest = split_cargo(command)[1]
    if rest and rest[0] in SMALL:
        return False
    chosen, left_out = [], []
    options = {"-p": chosen, "--package": chosen, "--exclude": left_out}
    words = iter(rest[:rest.index("--")] if "--" in rest else rest)
    for word in words:
        name, equals, value = word.partition("=")
        if word == "--manifest-path" or name == "--manifest-path" and equals:
            path = Path(value if equals else next(words, ""))
            if path.parent.name == "fuzz":
                return False
        elif name in options:
            options[name].append(value if equals else next(words, ""))
        elif word.startswith("-p") and len(word) > 2:
            chosen.append(word[2:].removeprefix("="))
    if chosen and not {"--workspace", "--all"} & set(rest):
        patterns = [name.rpartition("#")[2].partition("@")[0] for name in chosen]
        return any(fnmatch.fnmatch(name, pattern) for name in WINDOW for pattern in patterns)
    kept = {name for name in WINDOW if not any(fnmatch.fnmatch(name, pattern) for pattern in left_out)}
    # Only the views facade has integration tests. The parts library has no test or bench.
    if rest[:1] in (["test"], ["t"], ["bench"]) and not {"--lib", "--all-targets"} & set(rest):
        kept.discard("coldplate-view-parts")
    if rest[:1] == ["bench"]:
        kept.discard("coldplate-views")
    return bool(kept)


def memory_pressure(path=Path("/proc/pressure/memory")):
    # Pause starts when tasks spend at least 5% of the last ten seconds
    # waiting for memory, or all runnable work stalls for at least 1%.
    try:
        for line in path.read_text().splitlines():
            scope, *values = line.split()
            if scope in ("some", "full"):
                stalled = float(dict(v.split("=") for v in values)["avg10"])
                if stalled >= (5 if scope == "some" else 1):
                    return True
    except (OSError, ValueError, KeyError):
        pass  # Kernels without pressure accounting still have MemAvailable.
    return False


def in_parts(command):
    # Debug builds compile the window in two parts, all others in one.
    # An unknown command, such as install, can be a release build.
    rest = split_cargo(command)[1]
    words = rest[:rest.index("--")] if "--" in rest else rest
    if not words or words[0] not in CHECKED | {"t", "test", "r", "run"}:
        return False
    return not any(word.partition("=")[0] in ("--release", "--profile")
                   or re.match(r"-[vqh]*r", word) for word in words)


def build_kind(command, window):
    if command[0] == "podman":
        return "appimage"
    if command[0] == "flatpak-builder":
        return "flatpak"
    if not window and os.getenv("COLDPLATE_CARGO_LIVE") == "1":
        return "preview"
    args = split_cargo(command)[1]
    verb = args[0] if args else "build"
    verb = {"t": "test", "c": "check"}.get(verb, verb)
    action = verb if verb in ("test", "clippy", "check", "fuzz", "bench") else "build"
    return ("other-" if not window else "parts-" if in_parts(command) else "window-") + action


def peaks(path):
    try:
        values = [int(word) for word in path.read_text().split()]
        return values[-8:] if all(value > 0 for value in values) else []
    except (OSError, ValueError):
        return []


def estimate(path, alone=False):
    if "COLDPLATE_CARGO_BUILD_GIB" in os.environ:
        return setting("COLDPLATE_CARGO_BUILD_GIB", 0, 1) * KIB_PER_GIB
    # Cached runs can be tiny. Keep a cold-build floor and give the largest
    # recent sample 25% headroom, rounded up to a whole GiB. A build that
    # would run alone goes without the headroom: one large peak must not
    # keep every later build waiting on an idle computer.
    kind = path.name.removeprefix("peaks-").partition("-")[0]
    floor = {"parts": PARTS_GIB, "other": OTHER_GIB, "preview": OTHER_GIB}.get(kind, WINDOW_GIB)
    peak = max(peaks(path), default=0) * (4 if alone else 5)
    unit = 4 * KIB_PER_GIB
    return max(floor, (peak + unit - 1) // unit) * KIB_PER_GIB


def remember(path, peak):
    if not peak or "COLDPLATE_CARGO_BUILD_GIB" in os.environ:
        return
    try:
        with (path.parent / "admission.lock").open("a") as gate:
            fcntl.flock(gate, fcntl.LOCK_EX)
            samples = peaks(path)[-7:] + [peak]
            with NamedTemporaryFile(dir=path.parent, mode="w", delete=False) as tmp:
                try:
                    print(*samples, file=tmp, flush=True)
                    os.replace(tmp.name, path)
                finally:
                    Path(tmp.name).unlink(missing_ok=True)
    except OSError as error:
        print(f"tools/dev: could not save build peak: {error}", file=sys.stderr)


def identity(path):
    info = path.stat()
    return info.st_dev, info.st_ino


def compilers(proc=Path("/proc")):
    # Cargo inside a container may have no parent in the host command's
    # process tree. Its working directory still identifies the mounted tree.
    for process in proc.glob("[0-9]*"):
        try:
            if (process / "comm").read_text().strip() not in COMPILERS:
                continue
            fields = dict(line.split(":", 1) for line in (process / "status").read_text().splitlines())
            rss = int(fields["RssAnon"].split()[0])
            peak = int(fields["VmHWM"].split()[0])
            parent = proc / fields["PPid"].strip()
            owner = None
            for _ in range(10):
                name = (parent / "comm").read_text().strip()
                if name in ("cargo", "flatpak-builder"):
                    owner = identity(parent / "cwd")
                if name in ("flatpak-builder", "conmon", "systemd") or parent.name == "1":
                    break
                parent = proc / next(line.split()[1] for line in (parent / "status").read_text().splitlines()
                                     if line.startswith("PPid:"))
            if owner:
                yield owner, rss, peak
        except (OSError, ValueError, KeyError, IndexError, StopIteration):
            continue


def running_trees(directory):
    # Numeric slot files must remain readable by older worktrees. A separate
    # lock ties a tree to its reservation only while the launcher is alive.
    trees = {}
    for path in directory.glob("cargo-*.tree"):
        try:
            with path.open() as marker:
                try:
                    fcntl.flock(marker, fcntl.LOCK_SH | fcntl.LOCK_NB)
                except BlockingIOError:
                    dev, ino, cost = map(int, marker.read().split())
                    trees.setdefault((dev, ino), []).append(cost)
        except (OSError, ValueError):
            continue
    return trees


def compiler_memory(directory):
    trees = running_trees(directory)
    used = 0
    if trees:
        remaining = {tree: sum(costs) for tree, costs in trees.items()}
        for tree, resident, _ in compilers():
            credit = min(remaining.get(tree, 0), resident)
            used += credit
            remaining[tree] = remaining.get(tree, 0) - credit
    return used


def sample_peak(scheduler, tree):
    # The two checks in a worktree use different lock directories.
    # Both read this same script. Only measure while we are the sole
    # launcher here, even if one job uses a private queue.
    try:
        fcntl.flock(scheduler, fcntl.LOCK_EX | fcntl.LOCK_NB)
        total = high = 0
        for owner, resident, peak in compilers():
            if tree == owner:
                total += resident
                high = max(high, peak)
        return max(total, high)
    except BlockingIOError:
        return 0
    finally:
        fcntl.flock(scheduler, fcntl.LOCK_SH)


def fits(room, idle, cpus, reserve, cost):
    cores_per_build = min(cpus, 2)
    return room >= reserve + cost and idle + 0.25 * cores_per_build >= cores_per_build


def delays_nobody(room, reserve, cost, held, ahead):
    needed, spare = 0, reserve
    for its_cost, its_reserve, its_maximum in ahead:
        if len(held) >= its_maximum or room >= its_reserve + its_cost:
            return False
        needed += its_cost
        spare = max(spare, its_reserve)
    return not needed or not held or room + min(held) >= spare + needed + cost


def cost_of(slot):
    written = slot.read().strip()
    return int(written) if written.isdecimal() else WINDOW_GIB * KIB_PER_GIB


def join_queue(directory, cost, reserve, maximum):
    with (directory / "admission.lock").open("a") as gate:
        fcntl.flock(gate, fcntl.LOCK_EX)
        ticket = (directory / f"ticket-{time.monotonic_ns():020}").open("x+")
        fcntl.flock(ticket, fcntl.LOCK_EX | fcntl.LOCK_NB)
        ticket.write(f"{cost} {reserve} {maximum}")
        ticket.flush()
        return ticket


def waiting_ahead(directory, ticket):
    ahead = []
    for path in sorted(directory.glob("ticket-*")):
        if ticket and str(path) >= str(ticket.name):
            break
        with path.open("r") as probe:
            try:
                fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                ahead.append(tuple(map(int, probe.read().split())))
            else:
                path.unlink()
    return ahead


def try_slot(directory, cost, maximum, admit, ticket=None, *, sampled_at=None):
    with (directory / "admission.lock").open("a") as gate:
        fcntl.flock(gate, fcntl.LOCK_EX)
        if ticket:
            # A completion can change an estimate during the wait. Keep
            # our place, but let later requests see the new cost.
            ticket.seek(0)
            previous, limits = ticket.read().split(" ", 1)
            if int(previous) != cost:
                ticket.seek(0)
                ticket.write(f"{cost} {limits}")
                ticket.truncate()
                ticket.flush()
        ahead = waiting_ahead(directory, ticket)
        paths = set(directory.glob("cargo-*.lock"))
        for index in range(len(paths) + 1):
            suffix = "abc"[index] if index < 3 else str(index + 1)
            candidate = directory / f"cargo-{suffix}.lock"
            if candidate not in paths:
                break
        free = None
        held = []
        recent = 0
        for path in sorted(paths):
            with path.open("r") as probe:
                try:
                    fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    held.append(cost_of(probe))
                    if sampled_at is not None and os.fstat(probe.fileno()).st_mtime_ns >= sampled_at:
                        recent += 1
                else:
                    if free is None:
                        free = path
        if len(held) >= maximum or not admit(held, ahead, recent):
            return None, held, ahead
        slot = (free or candidate).open("a")
        try:
            fcntl.flock(slot, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            slot.close()
            return None, held, ahead
        slot.truncate(0)
        slot.write(str(cost))
        slot.flush()
        if ticket:
            Path(ticket.name).unlink(missing_ok=True)
            ticket.close()
        return slot, held, ahead


def timed_cargo(start):
    # tools/dev runs timeout inside the container, after taking a turn.
    if len(start) < 3 or not start[-2].isdecimal():
        return start
    if start[-3] == "timeout":
        return [*start[:-3], "cargo"]
    flag, _, seconds = start[-3].partition("=")
    if len(start) >= 4 and start[-4] == "timeout" and flag == "--kill-after" and seconds.isdecimal():
        return [*start[:-4], "cargo"]
    return start


def build_folder(root, command):
    start, rest = split_cargo(command)
    if not rest or rest[0] not in CHECKED | {"test", "t"}:
        return None
    if start[-1] != "cargo" or os.getenv("CARGO_BUILD_TARGET"):
        return None
    start = timed_cargo(start)
    if start != ["cargo"] and (len(start) < 3 or start[-3] != "_" or Path(start[-2]).resolve() != root):
        return None
    flags = rest[:rest.index("--")] if "--" in rest else rest
    if rest[0] in ("t", "test") and "--no-run" not in flags:
        return None
    excluded = {"--release", "--profile", "--target", "--config", "--target-dir",
                "--artifact-dir", "--manifest-path", "--fix"}
    if any(arg.partition("=")[0] in excluded or arg.startswith(("-C", "-Z"))
           or (arg.startswith("-") and not arg.startswith("--") and "r" in arg[1:])
           for arg in flags):
        return None
    target = next((os.environ[name] for name in TARGETS if os.environ.get(name)), "target")
    if "{" in target or "}" in target:
        return None
    folder = (root / target / "debug").resolve()
    return folder if folder.is_relative_to(root) else None


def folder_line(directory, folder):
    key = hashlib.sha256(os.fsencode(folder)).hexdigest()
    line = directory / ("folder-" + key)
    line.mkdir(mode=0o700, exist_ok=True)
    return line


def try_turn(line, ticket):
    return try_slot(line, 1, 1, lambda held, ahead, recent: not ahead, ticket)[0]


def folder_turn(directory, folder):
    if folder is None:
        return None
    line = folder_line(directory, folder)
    ticket = join_queue(line, 1, 0, 1)
    start = time.monotonic()
    reported = False
    while True:
        turn = try_turn(line, ticket)
        if turn is not None:
            elapsed = time.monotonic() - start
            if elapsed >= 1:
                print(f"tools/dev: waited {elapsed:.1f}s for the same build folder", file=sys.stderr)
            return turn
        if not reported:
            print("tools/dev: waiting for the same build folder", file=sys.stderr)
            reported = True
        time.sleep(0.1)


def take_cargo_slot(directory, command, window):
    if not directory.is_dir():
        raise ValueError(f"missing Cargo lock directory: {directory}")
    cpus = {f"cpu{cpu}" for cpu in os.sched_getaffinity(0)}
    reserve = setting("COLDPLATE_CARGO_RESERVE_GIB", RESERVE_GIB, RESERVE_GIB) * KIB_PER_GIB
    # Keep the old three-integer ticket format for worktrees sharing this queue.
    maximum = setting("COLDPLATE_CARGO_MAX_SLOTS", sys.maxsize, 1)
    history = directory / ("peaks-" + build_kind(command, window))
    start = next_report = blocked = time.monotonic()
    ticket = None
    while True:
        sampled_at = time.time_ns()
        before = cpu_times(cpus)
        time.sleep(0.25)
        after = cpu_times(cpus)
        if not before or not after:
            raise ValueError("no CPU samples in /proc/stat")
        idle = idle_cpus(before, after)
        cost = estimate(history)
        used = 0
        available, total = memory()
        if reserve + estimate(history, alone=True) > total:
            raise ValueError("build and reserve exceed RAM. Check the build estimate or COLDPLATE_CARGO_BUILD_GIB")
        pressure = False

        def admit(held, ahead, recent):
            nonlocal used, available, pressure, yielding
            # Recheck RAM under the admission lock. Never credit swap, unrelated
            # compilers or more than the reservation of the tree doing the work.
            used = compiler_memory(directory) if held else 0
            available, _ = memory()
            pressure = memory_pressure()
            if pressure or estimate(history) > cost:
                return False
            # A burst of requests can see the same idle CPUs. Account for
            # launches since the sample began, until we get a fresh reading.
            free = idle - recent * min(len(cpus), 2)
            room = available - max(0, sum(held) - used)
            needed = cost if held else estimate(history, alone=True)
            if not (fits(room, free, len(cpus), reserve, needed)
                    and delays_nobody(room, reserve, cost, held, ahead)):
                return False
            # Tickets carry the cost beside other builds. On an idle computer
            # a request ahead may need less. Once this one could start, let
            # those ahead try first.
            yielding = bool(not held and ahead) and time.monotonic() - blocked < HEAD_START
            return not yielding

        yielding = False
        slot, held, ahead = try_slot(directory, cost, maximum, admit, ticket, sampled_at=sampled_at)
        now = time.monotonic()
        if not yielding:
            blocked = now
        if slot is not None:
            if now - start >= 1 or os.environ.get("COLDPLATE_CARGO_TIMING") == "1":
                print(f"tools/dev: waited {now - start:.1f}s for a Cargo slot", file=sys.stderr)
            return slot
        if len(held) >= maximum:
            pressure = memory_pressure()
        if ticket is None:
            if not pressure and is_fresh(command):
                print("tools/dev: nothing to compile, no Cargo slot needed", file=sys.stderr)
                return None
            ticket = join_queue(directory, cost, reserve, maximum)
        if now >= next_report:
            print(f"tools/dev: waiting for a Cargo slot ({available / KIB_PER_GIB:.1f} GiB available, "
                  f"{idle:.1f} idle CPUs, {len(held)} builds running, "
                  f"{max(0, sum(held) - used) / KIB_PER_GIB:.1f} GiB kept for them, "
                  f"reserve {reserve // KIB_PER_GIB} GiB, build {cost // KIB_PER_GIB} GiB, "
                  f"{len(ahead)} waiting ahead)" + (" memory pressure" if pressure else ""), file=sys.stderr)
            next_report = now + 30
        time.sleep(0.75)


def run_build(directory, command, slot, kind, tree, turn=None):
    # Container launchers may close inherited files. Keep both locks on the
    # host. Pass them through to Cargo as well if the observer is interrupted.
    inherited = tuple(f.fileno() for f in (slot, turn) if f is not None)
    marker = Path(slot.name).with_suffix(".tree")
    peak = 0
    with marker.open("w") as active, Path(__file__).open() as scheduler:
        fcntl.flock(scheduler, fcntl.LOCK_SH)
        print(*tree, Path(slot.name).read_text().strip(), file=active, flush=True)
        fcntl.flock(active, fcntl.LOCK_EX)
        with subprocess.Popen(command, pass_fds=inherited) as job:
            def forward(signum, frame):
                job.send_signal(signum)

            signals = (signal.SIGINT, signal.SIGHUP, signal.SIGTERM)
            previous = {s: signal.signal(s, forward) for s in signals}
            try:
                while True:
                    try:
                        code = job.wait(timeout=1)
                        break
                    except subprocess.TimeoutExpired:
                        if "COLDPLATE_CARGO_BUILD_GIB" not in os.environ:
                            peak = max(peak, sample_peak(scheduler, tree))
            finally:
                for s, handler in previous.items():
                    signal.signal(s, handler)
    remember(directory / ("peaks-" + kind), peak)
    return code if code >= 0 else 128 - code


def run_package(directory, command):
    with take_cargo_slot(directory, command, True) as slot:
        return run_build(directory, command, slot, build_kind(command, True), identity(Path.cwd()))


def folder_test(directory):
    from unittest.mock import patch

    build = ["cargo", "build"]
    with patch.dict(os.environ, {}, clear=True):
        own = build_folder(directory, build)
        if own != directory / "target/debug":
            raise SystemExit("unexpected default Cargo build folder")
        for words in ("build --release", "test", "build --target x", "clippy --config=x",
                      "check --manifest-path ../Cargo.toml", "check --profile=dev", "run"):
            if build_folder(directory, ["cargo", *words.split()]) is not None:
                raise SystemExit(f"unexpected grouping for {words}")
        os.environ["CARGO_BUILD_TARGET_DIR"] = "target/fallback"
        if build_folder(directory, build) != directory / "target/fallback/debug":
            raise SystemExit("lost the configured target folder")
        os.environ["CARGO_TARGET_DIR"] = "target/local-ci"
        other = build_folder(directory, build)
        if other != directory / "target/local-ci/debug":
            raise SystemExit("lost the separate build folder")
        os.environ["CARGO_BUILD_BUILD_DIR"] = str(directory / "target")
        for words in ("build", "check", "clippy -- -D warnings", "test --no-run"):
            if build_folder(directory, ["_", str(directory), "cargo", *words.split()]) != own:
                raise SystemExit(f"lost shared build folder for {words}")
        for options in ([], ["--kill-after=10"]):
            timed = ["_", str(directory), "timeout", *options, "900", *build]
            if build_folder(directory, timed) != own:
                raise SystemExit("a timed build bypassed its shared folder")
            if build_folder(directory, [*timed, "--target-dir", "elsewhere"]) is not None:
                raise SystemExit("a timed build with its own target took the shared folder")
        if build_folder(directory, ["_", str(directory), "env", "900", *build]) is not None:
            raise SystemExit("treated another wrapper as timeout")
    line = folder_line(directory, own)
    with folder_turn(directory, own), folder_turn(directory, other):
        second = join_queue(line, 1, 0, 1)
        third = join_queue(line, 1, 0, 1)
        if try_turn(line, second) or try_turn(line, third):
            raise SystemExit("admitted two requests for one build folder")
    if try_turn(line, third):
        raise SystemExit("passed an earlier request for the same build folder")
    with try_turn(line, second):
        if try_turn(line, third):
            raise SystemExit("lost the next request for one build folder")
    with try_turn(line, third):
        abandoned = join_queue(line, 1, 0, 1)
        abandoned.close()
    with folder_turn(directory, own):
        if waiting_ahead(line, None):
            raise SystemExit("a dead request blocked the folder")


def package_test(directory):
    from unittest.mock import MagicMock, patch

    # A release build competes with a developer building the window.
    cargo = directory / "1"
    cargo.mkdir()
    (cargo / "comm").write_text("cargo\n")
    (cargo / "cwd").symlink_to(directory)
    compiler = directory / "123"
    compiler.mkdir()
    (compiler / "comm").write_text("rustc\n")
    (compiler / "status").write_text("RssAnon: 1024 kB\nVmHWM: 4096 kB\nVmSwap: 2048 kB\nPPid: 1\n")
    if list(compilers(directory)) != [(identity(directory), 1024, 4096)]:
        raise SystemExit("lost peak memory or counted swapped memory as resident")

    def running():
        return try_slot(directory, 0, sys.maxsize, lambda held, ahead, recent: False)[1]

    def launch(command, pass_fds):
        if command != ["flatpak-builder"] or running() != [13 * KIB_PER_GIB]:
            raise SystemExit("package command did not hold one full window reservation")
        if not pass_fds or compiler_memory(directory) != 1024:
            raise SystemExit("the controller lost its reservation or counted unrelated work")
        mock = MagicMock()
        mock.__enter__.return_value.wait.side_effect = [subprocess.TimeoutExpired(command, 1), 7]
        return mock

    script = directory / "cargo-slots.py"
    script.touch()
    samples = {"__file__": str(script), "memory": lambda: (15 * KIB_PER_GIB, 32 * KIB_PER_GIB),
               "idle_cpus": lambda before, after: 8, "memory_pressure": lambda: False,
               "compilers": lambda: [(identity(directory), 200, 300), (identity(Path.cwd()), 1024, 12 * KIB_PER_GIB)]}
    with (patch.dict(os.environ, {"COLDPLATE_CARGO_LIVE": "1"}, clear=True),
          patch.dict(globals(), samples), patch.object(subprocess, "Popen", launch),
          patch.object(time, "sleep", side_effect=[None])):
        with Path(__file__).open() as review, Path(__file__).open() as local:
            fcntl.flock(local, fcntl.LOCK_SH)
            if sample_peak(review, identity(Path.cwd())):
                raise SystemExit("combined compiler peaks from different checks in one worktree")
        if run_package(directory, ["flatpak-builder"]) != 7 or running():
            raise SystemExit("lost the package failure or kept its reservation")
        if estimate(directory / "peaks-flatpak") != 15 * KIB_PER_GIB or running_trees(directory):
            raise SystemExit("lost the package peak or kept its compiler credit")
        if estimate(directory / "peaks-appimage") != 13 * KIB_PER_GIB:
            raise SystemExit("mixed different package histories")


def adaptive_test(directory):
    from contextlib import ExitStack
    from unittest.mock import patch

    # A developer has room for a seventh small build. Pressure, a busy
    # CPU or a larger recent peak must still make it wait.
    pressure = directory / "pressure"
    if memory_pressure(pressure):
        raise SystemExit("missing pressure data blocked a build")
    for some, full, expected in ((4.99, .99, False), (5, 0, True), (2, 1, True)):
        pressure.write_text(f"some avg10={some} avg60=0\nfull avg10={full} avg60=0\n")
        if memory_pressure(pressure) != expected:
            raise SystemExit("wrong pressure threshold")
    with ExitStack() as stack, patch.dict(os.environ, {}, clear=True), patch.object(sys, "stderr"):
        command = ["cargo", "check", "-p", "coldplate-engine"]
        history = directory / "peaks-other-check"
        history.write_text("bad sample")
        if estimate(history) != 4 * KIB_PER_GIB:
            raise SystemExit("invalid history changed the default")
        remember(history, 5 * KIB_PER_GIB)
        if estimate(history) != 7 * KIB_PER_GIB:
            raise SystemExit("lost the margin over the observed peak")
        # A developer can still run a small test while an earlier check
        # waits for a larger estimate learned from a completed build.
        with join_queue(directory, 4, 2, 16) as first:
            try_slot(directory, 7, 16, lambda *_: False, first)
            if not delays_nobody(8, 2, 4, [], waiting_ahead(directory, None)):
                raise SystemExit("a stale estimate blocked a smaller job")
        for _ in range(8):
            remember(history, KIB_PER_GIB)
        if len(peaks(history)) != 8 or estimate(history) != 4 * KIB_PER_GIB:
            raise SystemExit("old peaks never expire or small runs lowered the floor")
        # The release window once needed 14 GiB. Its next build may start on an
        # idle computer with 16 GiB, but beside another build it needs 20.
        # Neither changes what a debug build in two parts asks for.
        parts = ["cargo", "check", "-p", "coldplate-ui"]
        release = ["cargo", "build", "--release", "-p", "coldplate-ui"]
        remember(directory / "peaks-window-build", 14 * KIB_PER_GIB)
        for line, room, small, expected in [(release, 16, 0, True), (release, 15.9, 0, False),
                                            (release, 19.9, 1, False), (release, 20, 1, True),
                                            (parts, 9.9, 1, False), (parts, 10, 1, True)]:
            with (ExitStack() as other,
                  patch.dict(globals(), {"memory": lambda: (int((room + small) * KIB_PER_GIB), 32 * KIB_PER_GIB),
                                         "memory_pressure": lambda: False, "is_fresh": lambda cmd: False}),
                  patch(__name__ + ".idle_cpus", return_value=10),
                  patch.object(time, "sleep", side_effect=[None, InterruptedError])):
                for _ in range(small):
                    os.utime(other.enter_context(try_slot(directory, KIB_PER_GIB, 6, lambda *_: True)[0]).name, (1, 1))
                try:
                    started = other.enter_context(take_cargo_slot(directory, line, True)) is not None
                except InterruptedError:
                    started = False
            if started != expected:
                raise SystemExit(f"wrong start for {line} with {room} GiB and {small} running")
        # Two people wait for the same release build. The first goes first,
        # also after a delay, but can't hold up the second if it doesn't
        # start. A computer with 18 GiB in all can still build alone.
        delays = {"none": {}, "pressure": {"memory_pressure": lambda: clock[0] < 9},
                  "low RAM": {"memory": lambda: ((15 if clock[0] < 9 else 16) * KIB_PER_GIB, 18 * KIB_PER_GIB)},
                  "a limit": {}}
        for why, readings in delays.items():
            for end, expected in ((2, False), (4, True)) if why == "none" else ((10, False), (14, True)):
                clock = [0]
                with ExitStack() as other:
                    other.enter_context(join_queue(directory, 18 * KIB_PER_GIB, 2 * KIB_PER_GIB, 16))
                    if why == "a limit":
                        running = try_slot(directory, KIB_PER_GIB, 6, lambda *_: True)[0]
                        other.callback(running.close)

                    def rest(seconds, end=end):
                        clock[0] += 1 if seconds > 0.5 else 0
                        if why == "a limit" and clock[0] == 9:
                            running.close()
                        if clock[0] > end:
                            raise InterruptedError

                    other.enter_context(patch.dict(os.environ, {"COLDPLATE_CARGO_MAX_SLOTS": "1"} if why == "a limit" else {}))
                    other.enter_context(patch.dict(globals(), {
                        "memory": lambda: (16 * KIB_PER_GIB, 18 * KIB_PER_GIB), "memory_pressure": lambda: False,
                        "is_fresh": lambda cmd: False, "idle_cpus": lambda before, after: 10, **readings}))
                    other.enter_context(patch.object(time, "sleep", rest))
                    other.enter_context(patch.object(time, "monotonic", lambda: clock[0]))
                    try:
                        started = other.enter_context(take_cargo_slot(directory, release, True)) is not None
                    except InterruptedError:
                        started = False
                if started != expected:
                    raise SystemExit(f"wrong turn after {end} s behind a request that may start alone, delay: {why}")
        for _ in range(6):
            held = stack.enter_context(try_slot(directory, 4 * KIB_PER_GIB, 6, lambda *_: True)[0])
            os.utime(held.name, (1, 1))
        with (patch.dict(os.environ, {"COLDPLATE_CARGO_MAX_SLOTS": "1"}),
              patch.dict(globals(), {"memory_pressure": lambda: True,
                                     "memory": lambda: (8 * KIB_PER_GIB, 32 * KIB_PER_GIB)}),
              patch(__name__ + ".is_fresh") as probe,
              patch.object(time, "sleep", side_effect=[None, InterruptedError])):
            try:
                take_cargo_slot(directory, command, False)
            except InterruptedError:
                pass
            probe.assert_not_called()
        with (patch.dict(globals(), {"memory": lambda: (30 * KIB_PER_GIB, 32 * KIB_PER_GIB),
                                     "is_fresh": lambda cmd: False}),
              patch.object(time, "sleep", side_effect=[None] * 5),
              patch(__name__ + ".memory_pressure", side_effect=[True, False, False]) as stalled,
              patch(__name__ + ".idle_cpus", side_effect=[10, 0, 10])):
            with take_cargo_slot(directory, command, False) as slot:
                if not slot or stalled.call_count != 3 or waiting_ahead(directory, None):
                    raise SystemExit("the seventh request failed to resume")


def self_test():
    from contextlib import ExitStack
    from tempfile import TemporaryDirectory

    samples = idle_cpus({"cpu0": (3, 6), "cpu1": (4, 8)}, {"cpu0": (5, 10), "cpu1": (8, 12)})
    if samples != 1.5:
        raise SystemExit("idle CPU calculation failed")
    for ram, idle, cpus, cost, held, used, expected in [
        (5, 16, 16, 4, [], 0, False),
        (6, 16, 16, 4, [], 0, True),
        (14, 16, 16, 13, [], 0, False),
        (15, 16, 16, 13, [], 0, True),
        (22, 16, 16, 13, [13], 0, False),
        (22, 16, 16, 4, [13], 0, True),
        (27, 16, 16, 13, [13], 0, False),
        (28, 16, 16, 13, [13], 0, True),
        (15, 16, 16, 13, [13], 13, True),
        (15, 16, 16, 13, [13], 16, True),
        (10, 16, 16, 4, [13, 4], 13, True),
        (9, 16, 16, 4, [13, 4], 13, False),
        (32, 1, 16, 4, [], 0, False),
        (32, 0.9, 1, 4, [], 0, True),
    ]:
        if fits(ram - max(0, sum(held) - used), idle, cpus, RESERVE_GIB, cost) != expected:
            raise SystemExit(f"wrong admission for {cost} GiB with {ram} GiB, {idle} idle CPUs, {held} held, {used} used")
    for line, expected in [
        ("cargo build", True),
        ("cargo clippy -p coldplate-engine -- -p coldplate-ui", False),
        ("cargo test --workspace --exclude coldplate-ui", True),
        ("cargo +1.95 t --all --exclude=coldplate-ui --no-run", True),
        ("cargo test --workspace --exclude coldplate-ui --exclude coldplate-views", False),
        ("cargo t --workspace --exclude coldplate-ui --exclude coldplate-views", False),
        ("cargo build --workspace --exclude coldplate-ui --exclude coldplate-views", True),
        ("cargo check -p coldplate-view-parts", True),
        ("cargo test -p coldplate-engine", False),
        ("cargo build --workspace --exclude coldplate-ui", True),
        ("cargo build -p coldplate-*", True),
        ("cargo clippy --bins --manifest-path fuzz/Cargo.toml", False),
    ]:
        if compiles_window(line.split()) != expected:
            raise SystemExit(f"wrong cost for {line}")
    for line, expected in [
        ("cargo build --locked --offline -p coldplate-ui", "parts-build"),
        ("cargo clippy --workspace --all-targets --locked -- -D warnings", "parts-clippy"),
        ("cargo +1.95 check --workspace --release", "window-check"),
        ("cargo build -vr", "window-build"),
        ("cargo build -rj2", "window-build"),
        ("cargo install --path crates/coldplate-ui --locked", "window-build"),
        ("cargo run -p coldplate-ui", "parts-build"),
        ("cargo test --profile=release", "window-test"),
        ("cargo test --workspace -- -r", "parts-test"),
        ("cargo bench", "window-bench"),
        ("podman run", "appimage"),
    ]:
        if build_kind(line.split(), True) != expected:
            raise SystemExit(f"wrong kind of build for {line}")
    if compiles_window(["cargo", "build", "-p", "coldplate-ui"], live=True):
        raise SystemExit("counted a live preview build as a build of the window")
    if fresh_check(["cargo", "build"]) != [*ASIDE, "cargo", "build", "--frozen"]:
        raise SystemExit("wrong check for a finished build")
    for line in ("cargo clippy --fix", "cargo build --target-dir=/tmp/other", "cargo build --manifest-path ../other/Cargo.toml",
                 "cargo check --config build.target-dir='/tmp/other'", "cargo run"):
        if fresh_check(line.split()):
            raise SystemExit(f"checks for a finished build of {line}, which can write elsewhere")
    window, small = (8, 6, 16), (4, 6, 16)
    for room, cost, held, ahead, expected in [
        (10, 4, [8], [], True),
        (10, 4, [8], [window], True),
        (13, 4, [4], [window], False),
        (13, 4, [], [window], True),
        (14, 4, [8], [window], False),
        (20, 4, [8], [window], False),
        (13, 4, [8, 4], [window], False),
        (10, 4, [8], [window, small], False),
        (9, 2, [4], [small], True),
        (10, 4, [4], [(8, 6, 1)], False),
        (20, 4, [4], [(8, 6, 1)], False),
        (14, 8, [], [(8, 12, 16)], True),
        (14, 4, [8], [(8, 12, 16)], False),
        (16, 4, [12], [(8, 12, 16)], True),
    ]:
        if delays_nobody(room, 6, cost, held, ahead) != expected:
            raise SystemExit(f"wrong turn for {cost} GiB with {room} GiB, {held} held, {ahead} ahead")
    with TemporaryDirectory() as root, ExitStack() as stack:
        directory = Path(root).resolve()
        # Preparing licence notices lists installed commands without compiling.
        # Listing tests still builds them. Only the former can run without locks.
        probe = [sys.executable, "-B", __file__, directory / "missing", "true", "cargo"]
        if not succeeds([*probe, "--list"]) or succeeds([*probe, "test", "--", "--list"]):
            raise SystemExit("wrong queue choice for listing Cargo commands or tests")
        package_test(directory)
        adaptive_test(directory)
        folder_test(directory)
        built, outside = directory / "built", directory / "outside"
        for folder in (built, outside):
            folder.mkdir()
            for name in ("emptied", "removed"):
                (folder / name).write_text("result")
        script = (": > emptied; rm -f removed; mkdir ran; printf new > new; (: > ../outside/emptied); "
                  "rm -f ../outside/removed; [ -d ran ] && [ ! -s emptied ] && [ ! -s new ]")
        if not succeeds([*ASIDE, "true"], built):
            print("This system cannot check for finished builds, so every build waits for a slot")
        elif not succeeds([*ASIDE, "sh", "-c", script], built):
            raise SystemExit("a check for a finished build did not run")
        for folder in (built, outside):
            if {path.name: path.read_text() for path in folder.iterdir()} != {"emptied": "result", "removed": "result"}:
                raise SystemExit(f"a check for a finished build changed the {folder.name} folder")

        def take(cost=1, maximum=sys.maxsize, admit=lambda *_: True, ticket=None):
            slot, held, _ = try_slot(directory, cost, maximum, admit, ticket)
            return slot and stack.enter_context(slot), sorted(held)

        slots = [take(cost)[0] for cost in (8, 4, 4, 4, 4, 4)]
        if take(maximum=6) != (None, [4, 4, 4, 4, 4, 8]):
            raise SystemExit("ignored an explicit limit or lost the running costs")
        slots.append(take(4)[0])
        if slots[-1] is None:
            raise SystemExit("imposed a default count limit")
        for slot in slots[:-2]:
            slot.close()
        if take(maximum=2)[0] is not None:
            raise SystemExit("lost a running build when capacity shrank")
        if take(admit=lambda held, ahead, recent: held != [4, 4])[0] is not None:
            raise SystemExit("ignored the cost of running builds")
        if take(2)[0] is None or take(maximum=3)[1] != [2, 4, 4]:
            raise SystemExit("kept the cost of a finished build")
        with (directory / "cargo-z.lock").open("a") as older:
            fcntl.flock(older, fcntl.LOCK_EX)
            if WINDOW_GIB * KIB_PER_GIB not in take(maximum=4)[1]:
                raise SystemExit("counted a build of unknown cost as small")
        tickets = [stack.enter_context(join_queue(directory, cost, 6, 16)) for cost in (8, 4, 2)]
        if waiting_ahead(directory, None) != [(8, 6, 16), (4, 6, 16), (2, 6, 16)] or waiting_ahead(directory, tickets[0]):
            raise SystemExit("lost the order of arrival")
        tickets[0].close()
        if waiting_ahead(directory, tickets[2]) != [(4, 6, 16)]:
            raise SystemExit("a waiter that died kept its place")
        if take(maximum=9, admit=lambda held, ahead, recent: not ahead)[0] is not None:
            raise SystemExit("a newcomer passed a waiting build")
        if take(maximum=9, admit=lambda held, ahead, recent: not ahead, ticket=tickets[1])[0] is None:
            raise SystemExit("held back the first in line")
        if waiting_ahead(directory, None) != [(2, 6, 16)]:
            raise SystemExit("a build that started kept its place in line")
    print("Cargo resource limits, build costs, finished builds, order, slot release and resizing: fine")


def main():
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        cargo_cache.self_test()
        return
    if sys.argv[1:2] == ["--window"]:
        sys.exit(0 if compiles_window(sys.argv[2:]) else 1)
    if sys.argv[1:2] == ["--package"]:
        if len(sys.argv) < 4:
            sys.exit("usage: cargo-slots.py --package DIRECTORY COMMAND [ARG ...]")
        sys.exit(run_package(Path(sys.argv[2]), sys.argv[3:]))
    if len(sys.argv) == 4 and sys.argv[1] in ("--save-deps", "--save-live-deps", "--seed", "--seed-live"):
        root, cache = map(Path, sys.argv[2:])
        if sys.argv[1] in ("--save-deps", "--save-live-deps"):
            try:
                count = cargo_cache.publish(root, cache, live=sys.argv[1] == "--save-live-deps")
                print(f"tools/dev: saved {count} dependencies", file=sys.stderr)
            except ValueError as error:
                sys.exit(f"tools/dev: {error}")
        else:
            try:
                if cargo_cache.seed(root, cache, live=sys.argv[1] == "--seed-live"):
                    print("tools/dev: reused compiled dependencies", file=sys.stderr)
            except (OSError, subprocess.CalledProcessError) as error:
                print(f"tools/dev: skipping dependency cache: {error}", file=sys.stderr)
        return
    if len(sys.argv) < 3:
        sys.exit("usage: cargo-slots.py DIRECTORY COMMAND [ARG ...] | --self-test")
    command = sys.argv[2:]
    live = os.environ.get("COLDPLATE_CARGO_LIVE") == "1"
    slot = turn = None
    if not NO_BUILD & set(split_cargo(command)[1][:1]):
        directory = Path(sys.argv[1])
        folder = build_folder(Path(__file__).resolve().parents[1], command)
        turn = folder_turn(directory, folder)
        if turn is not None:
            os.set_inheritable(turn.fileno(), True)
        window = compiles_window(command, live)
        slot = take_cargo_slot(directory, command, window)
    if os.environ.get("COLDPLATE_CARGO_TIMING") == "1":
        command = ["/usr/bin/time", "-f", "tools/dev: command %es after admission", *command]
    if slot is None:
        os.execvp(command[0], command)
    with slot:
        sys.exit(run_build(directory, command, slot, build_kind(command, window),
                           identity(Path(__file__).resolve().parents[1]), turn))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(f"tools/dev: {error}")
    except KeyboardInterrupt:
        sys.exit(130)
