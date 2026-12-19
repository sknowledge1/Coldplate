#!/usr/bin/env python3
import fcntl
import os
import subprocess
import sys
import time
from pathlib import Path

import cargo_cache

KIB_PER_GIB = 1024 * 1024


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


def capacity(available, idle, cpus, reserve, cost, maximum):
    memory_slots = max(0, (available - reserve) // cost)
    cores_per_build = min(cpus, 2)
    cpu_slots = int((idle + 0.25 * cores_per_build) / cores_per_build)
    return min(memory_slots, cpu_slots, maximum)


def try_slot(directory, limit):
    if not limit:
        return None
    with (directory / "admission.lock").open("a") as gate:
        fcntl.flock(gate, fcntl.LOCK_EX)
        paths = set(directory.glob("cargo-*.lock"))
        for index in range(len(paths) + 1):
            suffix = "abc"[index] if index < 3 else str(index + 1)
            candidate = directory / f"cargo-{suffix}.lock"
            if candidate not in paths:
                break
        free = None
        active = 0
        for path in sorted(paths):
            with path.open("a") as probe:
                try:
                    fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    active += 1
                    if active >= limit:
                        return None
                else:
                    if free is None:
                        free = path
        slot = (free or candidate).open("a")
        try:
            fcntl.flock(slot, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            slot.close()
            return None
        return slot


def take_cargo_slot(directory):
    if not directory.is_dir():
        raise ValueError(f"missing Cargo lock directory: {directory}")
    cpus = {f"cpu{cpu}" for cpu in os.sched_getaffinity(0)}
    reserve = setting("COLDPLATE_CARGO_RESERVE_GIB", 8, 0) * KIB_PER_GIB
    cost = setting("COLDPLATE_CARGO_BUILD_GIB", 6, 1) * KIB_PER_GIB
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
        limit = capacity(available, idle, len(cpus), reserve, cost, maximum)
        background = not limit and fallback and time.monotonic() - start >= fallback and available >= reserve + cost
        slot = try_slot(directory, 1 if background else limit)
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
                  f"{idle:.1f} idle CPUs, {limit} slots, reserve {reserve // KIB_PER_GIB} GiB, "
                  f"build {cost // KIB_PER_GIB} GiB)", file=sys.stderr)
            next_report = now + 30
        time.sleep(0.75)


def self_test():
    from contextlib import ExitStack
    from tempfile import TemporaryDirectory

    samples = idle_cpus({"cpu0": (3, 6), "cpu1": (4, 8)}, {"cpu0": (5, 10), "cpu1": (8, 12)})
    if samples != 1.5:
        raise SystemExit("idle CPU calculation failed")
    for ram, idle, cpus, maximum, expected in [
        (13, 16, 16, 16, 0),
        (14, 16, 16, 16, 1),
        (32, 16, 16, 16, 4),
        (32, 0, 16, 16, 0),
        (32, 4, 16, 16, 2),
        (32, 16, 16, 3, 3),
        (32, 0.9, 1, 1, 1),
    ]:
        if capacity(ram, idle, cpus, 8, 6, maximum) != expected:
            raise SystemExit(f"wrong capacity for {ram} GiB, {idle} idle CPUs, cap {maximum}")
    with TemporaryDirectory() as root, ExitStack() as stack:
        directory = Path(root)
        slots = [stack.enter_context(try_slot(directory, 4)) for _ in range(4)]
        if try_slot(directory, 4) is not None:
            raise SystemExit("overbooked slots")
        slots[0].close()
        slots[1].close()
        if try_slot(directory, 2) is not None:
            raise SystemExit("lost a running build when capacity shrank")
        stack.enter_context(try_slot(directory, 3))
    print("Cargo resource limits, slot release and resizing: fine")


def main():
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        cargo_cache.self_test()
        return
    if len(sys.argv) == 4 and sys.argv[1] in ("--save-deps", "--seed"):
        root, cache = map(Path, sys.argv[2:])
        kind = cargo_cache.flavour(root)
        if sys.argv[1] == "--save-deps":
            try:
                print(f"tools/dev: saved {cargo_cache.publish(root, cache, kind)} dependencies", file=sys.stderr)
            except ValueError as error:
                sys.exit(f"tools/dev: {error}")
        else:
            try:
                if cargo_cache.seed(root, cache, kind):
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
    with take_cargo_slot(Path(sys.argv[1])) as slot:
        os.set_inheritable(slot.fileno(), True)
        command = sys.argv[2:]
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
