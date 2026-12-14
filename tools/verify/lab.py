import argparse
import hashlib
import json
import platform
import re
import subprocess
import sys
import tempfile
from contextlib import ExitStack
from pathlib import Path

import proof

ROOT = Path(__file__).resolve().parents[2]
IPC = ROOT / "crates/coldplate-ipc/src"


def catalogue(ipc=IPC):
    protocol = re.search(r"pub const PROTOCOL: u32 = (\d+);", (ipc / "lib.rs").read_text())
    result = {"protocol": int(protocol[1]), "Request": {}, "Event": {}}
    for file in sorted((ipc / "messages").glob("*.rs")):
        for name, content in re.findall(r"^enum (Request|Event) \{\n(.*?)^\}", file.read_text(), re.M | re.S):
            for entry in re.split(r"(?m)(?=^    [A-Z])", content):
                if not entry.strip():
                    continue
                variant = re.match(r"    (\w+)", entry)[1]
                key = re.sub(r"(?<!^)([A-Z])", r"-\1", variant).lower()
                if key in result[name]:
                    raise ValueError(f"duplicate {name} {key}")
                fields = {field.replace("_", "-"): kind for field, kind in
                          re.findall(r"^        (\w+): (.+),$", entry, re.M)}
                result[name][key] = {"group": file.stem, "fields": fields}
    if not result["Request"] or not result["Event"]:
        raise ValueError("missing protocol definitions")
    return result


def compare(before, after):
    return {"before": hashlib.sha256(before).hexdigest(), "after": hashlib.sha256(after).hexdigest(),
            "changes": [{"offset": i, "from": before[i] if i < len(before) else None,
                         "to": after[i] if i < len(after) else None}
                        for i in range(max(len(before), len(after))) if before[i:i+1] != after[i:i+1]]}


def request(sock, reader, message, until, names):
    if message["type"] not in names["Request"] or until not in names["Event"]:
        raise ValueError("unknown message")
    sock.sendall(json.dumps(message).encode() + b"\n")
    for _ in range(1024):
        packet = reader.readline(8 * 1024 * 1024)
        if not packet:
            raise ConnectionError("service disconnected")
        event = json.loads(packet)
        if event["type"] == "failed" and until != "failed":
            raise RuntimeError("service refused request")
        if event["type"] == until and all(event.get(k) == message[k] for k in ("serial", "query")
                                          if k in message and k in event):
            return event
    raise TimeoutError(until)


def run(family, steps, fresh=False):
    common = subprocess.check_output(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                                     cwd=ROOT, text=True).strip()
    tests = Path(common).parent / "internal_use/tests"
    suite = tests / "customer_uses"
    if not (suite / "scenarios/rig.py").is_file():
        raise ValueError("the local paired simulator is required for service runs")
    sys.path.insert(0, str(suite))
    from scenarios import cases, rig
    from scenarios.models import serial
    names = catalogue()
    cache = tests / "verification"
    command = ["lab", family, proof.digest(steps)]
    system = [platform.platform(), sys.version, subprocess.check_output(["rpm", "-qa"], text=True).splitlines()]
    binaries = [ROOT / "target/debug" / name for name in ("coldplated", "coldplatectl")]

    def identify():
        paths = [*binaries, Path(__file__), Path(proof.__file__), *suite.joinpath("scenarios").glob("*.py"),
                 suite / "scenarios/standin.c", "/usr/bin/gcc", "/usr/bin/bwrap"]
        return proof.digest([command, system, names, proof.fingerprint(ROOT, paths)])

    token = identify()
    pointer = cache / (token + ".result")

    def valid(key):
        if not pointer.is_file() or not pointer.with_suffix(".sha256").is_file():
            return False
        result = Path(pointer.read_text())
        return result.is_file() and rig.digest(result) == pointer.with_suffix(".sha256").read_text()

    def execute():
        folder = Path(tempfile.mkdtemp(prefix="lab-", dir=tests))
        print(folder, flush=True)
        result = exercise(family, steps, names, folder, rig, cases, serial)
        pointer.write_text(str(result))
        pointer.with_suffix(".sha256").write_text(rig.digest(result))
        return 0

    def unchanged():
        if token != identify():
            raise RuntimeError("the simulator inputs changed")
        return token

    proof.cached(cache, command, unchanged, execute, fresh, valid)
    print("Both original simulated reports match.", pointer.read_text())


def exercise(family, steps, names, folder, rig, cases, serial):
    with rig.Rig(ROOT, folder, family) as pair, ExitStack() as connection:
        sock = None
        transcript = []
        before = dict(pair.initial)
        for item in steps:
            if pair.daemon is None:
                pair.start()
            if isinstance(item, str):
                connection.close()
                sock = None
                if item == "restore":
                    pair.cli_sha = rig.digest(ROOT / "target/debug/coldplatectl")
                    cases.exercise(pair)
                elif item in ("faults", "patterns") and family == "quadro":
                    getattr(cases, item)(pair)
                else:
                    raise ValueError("unknown scenario for family")
                transcript.append(item)
            else:
                message = dict(item["send"])
                if "device" in item:
                    message["serial"] = serial({"target": pair.target, "peer": pair.peer}[item["device"]])
                until = item.get("until", "done")
                if sock is None or until == "done":
                    connection.close()
                    sock = connection.enter_context(rig.connect(pair.socket))
                    reader = connection.enter_context(sock.makefile("rb"))
                    sock.settimeout(30)
                transcript.append(request(sock, reader, message, until, names))
            for n in before:
                after = pair.settings(n)
                if after != before[n]:
                    transcript.append({"device": n, **compare(before[n], after)})
                    before[n] = after
        pair.check_restored()
        report = {"service": pair.sha, "protocol": names["protocol"], "transcript": transcript,
                  "devices": {n: compare(data, pair.settings(n)) for n, data in pair.initial.items()}}
    result = folder / "result.json"
    result.write_text(json.dumps(report, indent=2))
    return result


def main():
    cli = argparse.ArgumentParser(description="Inspect the service protocol and replay isolated scenarios.")
    commands = cli.add_subparsers(dest="action", required=True)
    commands.add_parser("catalogue")
    diff = commands.add_parser("diff")
    diff.add_argument("reports", nargs=2, type=Path)
    lab = commands.add_parser("run")
    lab.add_argument("family", choices=["quadro", "aquaero", "highflow", "d5next"])
    lab.add_argument("steps", type=Path)
    lab.add_argument("--fresh", action="store_true")
    args = cli.parse_args()
    if args.action == "run":
        run(args.family, json.loads(args.steps.read_text()), args.fresh)
    elif args.action == "diff":
        print(json.dumps(compare(*(f.read_bytes() for f in args.reports)), indent=2))
    else:
        print(json.dumps(catalogue(), indent=2))


if __name__ == "__main__":
    main()
