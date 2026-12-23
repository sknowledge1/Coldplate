#!/usr/bin/env python3
import fcntl
import fnmatch
import os
import subprocess
import sys
import time
from pathlib import Path

import cargo_cache

KIB_PER_GIB = 1024 * 1024
WINDOW = {"coldplate-ui", "coldplate-views"}
WINDOW_GIB = 8
OTHER_GIB = 4
RESERVE_GIB = 6
NO_BUILD = {"about", "deny", "fetch", "metadata", "tree", "update"}
SMALL = NO_BUILD | {"fuzz"}
CHECKED = {"b", "build", "c", "check", "clippy"}
LAYER = """mount -o remount,bind,ro=recursive / && mount -t tmpfs tmpfs /mnt && mkdir /mnt/changes /mnt/work &&
mount -t overlay -o "lowerdir=$PWD,upperdir=/mnt/changes,workdir=/mnt/work,userxattr" overlay "$PWD" &&
cd "$PWD" && exec env --ignore-signal=XFSZ prlimit --fsize=0 timeout 10 "$@"
"""
ASIDE = ["unshare", "--map-root-user", "--mount", "sh", "-c", LAYER, "_"]
TARGETS = ("CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_BUILD_DIR")
COMPILERS = {"rustc", "clippy-driver"}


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
    return bool(check) and succeeds(check)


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
            if path.parent.name in ("fuzz", "source"):
                return False
        elif name in options:
            options[name].append(value if equals else next(words, ""))
        elif word.startswith("-p") and len(word) > 2:
            chosen.append(word[2:].removeprefix("="))
    if chosen and not {"--workspace", "--all"} & set(rest):
        patterns = [name.rpartition("#")[2].partition("@")[0] for name in chosen]
        return any(fnmatch.fnmatch(name, pattern) for name in WINDOW for pattern in patterns)
    kept = {name for name in WINDOW if not any(fnmatch.fnmatch(name, pattern) for pattern in left_out)}
    if rest[:1] in (["test"], ["t"], ["bench"]):
        kept.discard("coldplate-views")
    return bool(kept)


def compiler_memory():
    used = 0
    for process in Path("/proc").glob("[0-9]*"):
        try:
            if (process / "comm").read_text().strip() not in COMPILERS:
                continue
            for line in (process / "status").read_text().splitlines():
                if line.startswith(("RssAnon:", "VmSwap:")):
                    used += int(line.split()[1])
        except (OSError, ValueError, IndexError):
            continue
    return used


def fits(room, idle, cpus, reserve, cost):
    cores_per_build = min(cpus, 2)
    return room >= reserve + cost, idle + 0.25 * cores_per_build >= cores_per_build


def delays_nobody(room, reserve, cost, held, ahead):
    needed, spare = 0, reserve
    for its_cost, its_reserve, its_maximum in ahead:
        if len(held) >= its_maximum:
            continue
        if room >= its_reserve + its_cost:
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
        ticket = (directory / f"ticket-{time.monotonic_ns():020}").open("x")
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


def try_slot(directory, cost, maximum, admit, ticket=None):
    with (directory / "admission.lock").open("a") as gate:
        fcntl.flock(gate, fcntl.LOCK_EX)
        ahead = waiting_ahead(directory, ticket)
        paths = set(directory.glob("cargo-*.lock"))
        for index in range(len(paths) + 1):
            suffix = "abc"[index] if index < 3 else str(index + 1)
            candidate = directory / f"cargo-{suffix}.lock"
            if candidate not in paths:
                break
        free = None
        held = []
        for path in sorted(paths):
            with path.open("r") as probe:
                try:
                    fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    held.append(cost_of(probe))
                else:
                    if free is None:
                        free = path
        if len(held) >= maximum or not admit(held, ahead):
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


def take_cargo_slot(directory, command, window):
    if not directory.is_dir():
        raise ValueError(f"missing Cargo lock directory: {directory}")
    cpus = {f"cpu{cpu}" for cpu in os.sched_getaffinity(0)}
    reserve = setting("COLDPLATE_CARGO_RESERVE_GIB", RESERVE_GIB, 0) * KIB_PER_GIB
    cost = setting("COLDPLATE_CARGO_BUILD_GIB", WINDOW_GIB if window else OTHER_GIB, 1) * KIB_PER_GIB
    maximum = setting("COLDPLATE_CARGO_MAX_SLOTS", len(cpus), 1)
    fallback = setting("COLDPLATE_CARGO_LOW_PRIORITY_AFTER", 0, 0)
    start = next_report = time.monotonic()
    ticket = None
    while True:
        before = cpu_times(cpus)
        time.sleep(0.25)
        after = cpu_times(cpus)
        if not before or not after:
            raise ValueError("no CPU samples in /proc/stat")
        idle = idle_cpus(before, after)
        available, total = memory()
        if reserve + cost > total:
            raise ValueError("build and reserve exceed RAM. Adjust COLDPLATE_CARGO_BUILD_GIB or COLDPLATE_CARGO_RESERVE_GIB")
        used = compiler_memory()
        patient = fallback and time.monotonic() - start >= fallback
        background = False

        def admit(held, ahead):
            nonlocal background
            room = available - max(0, sum(held) - used)
            memory_fits, cpu_fits = fits(room, idle, len(cpus), reserve, cost)
            background = memory_fits and not cpu_fits and patient and not held
            return memory_fits and (cpu_fits or background) and delays_nobody(room, reserve, cost, held, ahead)

        slot, held, ahead = try_slot(directory, cost, maximum, admit, ticket)
        now = time.monotonic()
        if slot is not None:
            if background:
                os.nice(10)
                os.environ["CARGO_BUILD_JOBS"] = "1"
                print("tools/dev: using one low priority build job", file=sys.stderr)
            if now - start >= 1 or os.environ.get("COLDPLATE_CARGO_TIMING") == "1":
                print(f"tools/dev: waited {now - start:.1f}s for a Cargo slot", file=sys.stderr)
            return slot
        if ticket is None:
            if is_fresh(command):
                print("tools/dev: nothing to compile, no Cargo slot needed", file=sys.stderr)
                return None
            ticket = join_queue(directory, cost, reserve, maximum)
        if now >= next_report:
            print(f"tools/dev: waiting for a Cargo slot ({available / KIB_PER_GIB:.1f} GiB available, "
                  f"{idle:.1f} idle CPUs, {len(held)} builds running, "
                  f"{max(0, sum(held) - used) / KIB_PER_GIB:.1f} GiB kept for them, "
                  f"reserve {reserve // KIB_PER_GIB} GiB, build {cost // KIB_PER_GIB} GiB, "
                  f"{len(ahead)} waiting ahead)", file=sys.stderr)
            next_report = now + 30
        time.sleep(0.75)


def self_test():
    from contextlib import ExitStack
    from tempfile import TemporaryDirectory

    samples = idle_cpus({"cpu0": (3, 6), "cpu1": (4, 8)}, {"cpu0": (5, 10), "cpu1": (8, 12)})
    if samples != 1.5:
        raise SystemExit("idle CPU calculation failed")
    for ram, idle, cpus, cost, held, used, expected in [
        (13, 16, 16, 8, [], 0, (False, True)),
        (14, 16, 16, 8, [], 0, (True, True)),
        (10, 16, 16, 4, [], 0, (True, True)),
        (20, 16, 16, 8, [8], 0, (False, True)),
        (22, 16, 16, 8, [8], 0, (True, True)),
        (14, 16, 16, 8, [8], 8, (True, True)),
        (14, 16, 16, 8, [8], 11, (True, True)),
        (14, 16, 16, 4, [8, 4], 8, (True, True)),
        (13, 16, 16, 4, [8, 4], 8, (False, True)),
        (32, 1, 16, 4, [], 0, (True, False)),
        (32, 0.9, 1, 4, [], 0, (True, True)),
    ]:
        if fits(ram - max(0, sum(held) - used), idle, cpus, 6, cost) != expected:
            raise SystemExit(f"wrong admission for {cost} GiB with {ram} GiB, {idle} idle CPUs, {held} held, {used} used")
    for line, live, expected in [
        ("cargo build", False, True),
        ("cargo clippy --locked --all-targets -p coldplate-ui -- -D warnings", False, True),
        ("cargo clippy -p coldplate-engine -- -p coldplate-ui", False, False),
        ("env A=1 timeout 60 cargo +1.95 check --workspace --all-targets", False, True),
        ("cargo test --workspace --exclude coldplate-ui", False, False),
        ("cargo build --workspace --exclude coldplate-ui", False, True),
        ("cargo test --package=coldplatectl --features bench", False, False),
        ("cargo build -pcoldplate-views", False, True),
        ("cargo build -p coldplate-*", False, True),
        ("cargo clippy --bins --manifest-path fuzz/Cargo.toml", False, False),
        ("cargo build --release --manifest-path=Cargo.toml", False, True),
        ("cargo +nightly fuzz run page", False, False),
        ("cargo deny check licenses", False, False),
        ("cargo build -p coldplate-ui", True, False),
        ("make everything", False, True),
    ]:
        if compiles_window(line.split(), live) != expected:
            raise SystemExit(f"wrong cost for {line}")
    for line, expected in [
        ("cargo build --locked", "@ cargo build --frozen --locked"),
        ("env A=1 cargo +1.95 clippy --frozen -- -D warnings", "env A=1 @ cargo +1.95 clippy --frozen -- -D warnings"),
        ("cargo clippy --fix", None),
        ("cargo build --target-dir target/live", "@ cargo build --frozen --target-dir target/live"),
        ("cargo build --target-dir=/tmp/other", None),
        ("cargo build --manifest-path ../other/Cargo.toml", None),
        ("cargo check --config build.target-dir='/tmp/other'", None),
        ("cargo test --locked", None),
        ("cargo run", None),
        ("cargo", None),
        ("make everything", None),
    ]:
        start, mark, rest = (expected or "").partition("@")
        if fresh_check(line.split()) != (expected and [*start.split(), *ASIDE, *rest.split()]):
            raise SystemExit(f"wrong check for a finished build of {line}")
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
        (10, 4, [4], [(8, 6, 1)], True),
        (14, 8, [], [(8, 12, 16)], True),
        (14, 4, [8], [(8, 12, 16)], False),
        (16, 4, [12], [(8, 12, 16)], True),
    ]:
        if delays_nobody(room, 6, cost, held, ahead) != expected:
            raise SystemExit(f"wrong turn for {cost} GiB with {room} GiB, {held} held, {ahead} ahead")
    with TemporaryDirectory() as root, ExitStack() as stack:
        directory = Path(root)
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

        def take(cost=1, maximum=4, admit=lambda held, ahead: True, ticket=None):
            slot, held, _ = try_slot(directory, cost, maximum, admit, ticket)
            return slot and stack.enter_context(slot), sorted(held)

        slots = [take(cost)[0] for cost in (8, 4, 4, 4)]
        if take() != (None, [4, 4, 4, 8]):
            raise SystemExit("overbooked slots or lost their costs")
        slots[0].close()
        slots[1].close()
        if take(maximum=2)[0] is not None:
            raise SystemExit("lost a running build when capacity shrank")
        if take(admit=lambda held, ahead: held != [4, 4])[0] is not None:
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
        if take(maximum=9, admit=lambda held, ahead: not ahead)[0] is not None:
            raise SystemExit("a newcomer passed a waiting build")
        if take(maximum=9, admit=lambda held, ahead: not ahead, ticket=tickets[1])[0] is None:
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
    if len(sys.argv) == 4 and sys.argv[1] in ("--save-deps", "--seed", "--seed-live"):
        root, cache = map(Path, sys.argv[2:])
        kind = cargo_cache.flavour(root)
        if sys.argv[1] == "--save-deps":
            try:
                print(f"tools/dev: saved {cargo_cache.publish(root, cache, kind)} dependencies", file=sys.stderr)
            except ValueError as error:
                sys.exit(f"tools/dev: {error}")
        else:
            try:
                if cargo_cache.seed(root, cache, kind, live=sys.argv[1] == "--seed-live"):
                    print("tools/dev: reused compiled dependencies", file=sys.stderr)
            except (OSError, subprocess.CalledProcessError) as error:
                print(f"tools/dev: skipping dependency cache: {error}", file=sys.stderr)
        return
    if len(sys.argv) == 4 and sys.argv[1] == "--note":
        root = Path(sys.argv[2])
        try:
            cargo_cache.note(root, cargo_cache.flavour(root), sys.argv[3] == "first")
        except OSError as error:
            print(f"tools/dev: debug setting not recorded: {error}", file=sys.stderr)
        return
    if len(sys.argv) < 3:
        sys.exit("usage: cargo-slots.py DIRECTORY COMMAND [ARG ...] | --self-test")
    command = sys.argv[2:]
    live = os.environ.get("COLDPLATE_CARGO_LIVE") == "1"
    slot = None
    if not NO_BUILD & set(split_cargo(command)[1][:1]):
        slot = take_cargo_slot(Path(sys.argv[1]), command, compiles_window(command, live))
    if slot is not None:
        os.set_inheritable(slot.fileno(), True)
    if os.environ.get("COLDPLATE_CARGO_TIMING") == "1":
        command = ["/usr/bin/time", "-f", "tools/dev: command %es after admission", *command]
    os.execvp(command[0], command)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(f"tools/dev: {error}")
    except KeyboardInterrupt:
        sys.exit(130)
