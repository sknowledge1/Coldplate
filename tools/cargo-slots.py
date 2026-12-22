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
SMALL = {"about", "deny", "fetch", "fuzz", "metadata", "tree", "update"}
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


def compiles_window(command, live=False):
    if live or "cargo" not in command:
        return not live
    rest = command[command.index("cargo") + 1:]
    if rest and rest[0].startswith("+"):
        rest = rest[1:]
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


def fits(available, idle, cpus, reserve, cost, held, used):
    promised = max(0, sum(held) - used)
    cores_per_build = min(cpus, 2)
    return available - promised >= reserve + cost, idle + 0.25 * cores_per_build >= cores_per_build


def cost_of(slot):
    written = slot.read().strip()
    return int(written) if written.isdecimal() else WINDOW_GIB * KIB_PER_GIB


def try_slot(directory, cost, maximum, admit):
    with (directory / "admission.lock").open("a") as gate:
        fcntl.flock(gate, fcntl.LOCK_EX)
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
        if len(held) >= maximum or not admit(held):
            return None, held
        slot = (free or candidate).open("a")
        try:
            fcntl.flock(slot, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            slot.close()
            return None, held
        slot.truncate(0)
        slot.write(str(cost))
        slot.flush()
        return slot, held


def take_cargo_slot(directory, window):
    if not directory.is_dir():
        raise ValueError(f"missing Cargo lock directory: {directory}")
    cpus = {f"cpu{cpu}" for cpu in os.sched_getaffinity(0)}
    reserve = setting("COLDPLATE_CARGO_RESERVE_GIB", RESERVE_GIB, 0) * KIB_PER_GIB
    cost = setting("COLDPLATE_CARGO_BUILD_GIB", WINDOW_GIB if window else OTHER_GIB, 1) * KIB_PER_GIB
    maximum = setting("COLDPLATE_CARGO_MAX_SLOTS", len(cpus), 1)
    fallback = setting("COLDPLATE_CARGO_LOW_PRIORITY_AFTER", 0, 0)
    start = next_report = time.monotonic()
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

        def admit(held):
            nonlocal background
            memory_fits, cpu_fits = fits(available, idle, len(cpus), reserve, cost, held, used)
            background = memory_fits and not cpu_fits and patient and not held
            return memory_fits and (cpu_fits or background)

        slot, held = try_slot(directory, cost, maximum, admit)
        now = time.monotonic()
        if slot is not None:
            if background:
                os.nice(10)
                os.environ["CARGO_BUILD_JOBS"] = "1"
                print("tools/dev: using one low priority build job", file=sys.stderr)
            if now - start >= 1 or os.environ.get("COLDPLATE_CARGO_TIMING") == "1":
                print(f"tools/dev: waited {now - start:.1f}s for a Cargo slot", file=sys.stderr)
            return slot
        if now >= next_report:
            print(f"tools/dev: waiting for a Cargo slot ({available / KIB_PER_GIB:.1f} GiB available, "
                  f"{idle:.1f} idle CPUs, {len(held)} builds running, "
                  f"{max(0, sum(held) - used) / KIB_PER_GIB:.1f} GiB kept for them, "
                  f"reserve {reserve // KIB_PER_GIB} GiB, build {cost // KIB_PER_GIB} GiB)", file=sys.stderr)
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
        if fits(ram, idle, cpus, 6, cost, held, used) != expected:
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
    with TemporaryDirectory() as root, ExitStack() as stack:
        directory = Path(root)

        def take(cost=1, maximum=4, admit=lambda held: True):
            slot, held = try_slot(directory, cost, maximum, admit)
            return slot and stack.enter_context(slot), sorted(held)

        slots = [take(cost)[0] for cost in (8, 4, 4, 4)]
        if take() != (None, [4, 4, 4, 8]):
            raise SystemExit("overbooked slots or lost their costs")
        slots[0].close()
        slots[1].close()
        if take(maximum=2)[0] is not None:
            raise SystemExit("lost a running build when capacity shrank")
        if take(admit=lambda held: held != [4, 4])[0] is not None:
            raise SystemExit("ignored the cost of running builds")
        if take(2)[0] is None or take(maximum=3)[1] != [2, 4, 4]:
            raise SystemExit("kept the cost of a finished build")
        with (directory / "cargo-z.lock").open("a") as older:
            fcntl.flock(older, fcntl.LOCK_EX)
            if WINDOW_GIB * KIB_PER_GIB not in take(maximum=4)[1]:
                raise SystemExit("counted a build of unknown cost as small")
    print("Cargo resource limits, build costs, slot release and resizing: fine")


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
    with take_cargo_slot(Path(sys.argv[1]), compiles_window(command, live)) as slot:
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
