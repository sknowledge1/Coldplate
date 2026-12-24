import json
import os
import secrets
import shutil
import signal
import socket
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BINARIES = ("target/live/debug/coldplate", "target/debug/coldplate", "target/release/coldplate")
LETTERS = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"
WITHOUT_OCTO = ("--demo-octo-replacement",)
SETS = {
    "octo": ((), ()),
    "all": ((), None),
    "quadros": ((*WITHOUT_OCTO, "--demo-quadros", "2"), ("QUADRO",)),
    "aquaero": (WITHOUT_OCTO, ("aquaero",)),
    "pumps": (WITHOUT_OCTO, ("D5 NEXT", "aquastream XT")),
    "readings": (WITHOUT_OCTO, ("LEAKSHIELD",)),
    "none": (WITHOUT_OCTO, ()),
}


def claim_port():
    while True:
        port = 20000 + secrets.randbelow(10000)
        claim = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
        try:
            claim.bind(f"\0coldplate-web-{port}")
        except OSError:
            claim.close()
            continue
        with socket.socket() as probe:
            if probe.connect_ex(("127.0.0.1", port)):
                return port, claim
        claim.close()


def binary(given=None):
    if given:
        return Path(given).resolve(strict=True)
    found = [ROOT / name for name in BINARIES if (ROOT / name).is_file()]
    if not found:
        raise SystemExit("build the window first: COLDPLATE_CARGO_LIVE=1 tools/dev cargo build -p coldplate-ui")
    return max(found, key=lambda path: path.stat().st_mtime)


def control(name, kind, value=0.0, press="absolute", tray=True):
    return {"id": name.lower().replace(" ", "-"), "kind": kind, "name": name, "press": press, "value": value, "tray": tray}


def automation():
    def profile(name, colour, icon, octo):
        return {"name": name, "colour": colour, "icon": icon,
                "actions": [{"do": "device-profile", "profile": octo, "serial": "00000-00000"}]}

    boost = {"id": "boost", "name": "Fan boost", "unit": "percent", "maximum": 100.0, "startup": 25.0, "icon": "fan",
             "controls": [control("Slider", "slider"), control("Step up", "button", 25.0, "loop"),
                          control("Back to start", "action", press="reset", tray=False)]}
    limit = {"id": "limit", "name": "Water limit", "unit": "celsius", "decimals": 1, "minimum": 30.0, "maximum": 50.0,
             "startup": 42.0, "controls": [control("Slider", "slider")]}
    return {"inputs": [boost, limit],
            "profiles": {"automatic": False, "profiles": [
                profile("Silent", 0x4A90D9, "moon", 1), profile("Desktop", 0x2A9D8F, "leaf", 2),
                profile("Gaming", 0xD9962B, "gamepad", 3), profile("Full Power", 0xC8553D, "bolt", 4)]}}


FURNISHED = [
    {"do": "switch-global", "profile": 2},
    *({"do": "name", "slot": f"fan{number}", "name": name} for number, name in enumerate(
        ("Radiator Top", "Radiator Front", "Radiator Rear", "Case Front", "Case Rear", "VRM", "Pump", "Spare"), 1)),
    *({"do": "name", "slot": f"sensor{number}", "name": name} for number, name in enumerate(
        ("Water Temperature", "Water Return", "Air Intake", "Case Air"), 1)),
    *({"do": "fan", "fan": fan, "key": key, "value": value} for fan, key, value in (
        (1, "mode", 2), (1, "source", 0), (2, "mode", 2), (2, "source", 0), (3, "mode", 3), (4, "mode", 0), (4, "power", 3500),
        (5, "mode", 0), (5, "power", 3800), (6, "mode", 1), (6, "source", 0), (6, "target-temperature", 3500), (7, "mode", 0),
        (7, "power", 6400), (8, "mode", 0), (8, "power", 0))),
]


def furnish(chrome, live):
    page = chrome.page("phone")
    page.open(f"http://127.0.0.1:{live.port}/#{live.code}")
    page.until("typeof S === 'object' && S.online && S.topics.fans")
    code = """(async (wishes) => { const refused = []; for (const wish of wishes) {
        let answer = await (await call("POST", "/ask", JSON.stringify(wish))).json();
        if (answer.pump_edit) answer = await (await call("POST", "/ask", JSON.stringify({...wish, pump_edit: answer.pump_edit}))).json();
        if (!answer.ok) refused.push(JSON.stringify([wish, answer]));
        if (wish.do === "switch-global") await new Promise((done) => setTimeout(done, 2500));
    } return refused; })"""
    refused = page.js(f"{code}({json.dumps(FURNISHED)})", wait=True)
    page.close()
    if refused:
        raise SystemExit("the demo refused:\n" + "\n".join(refused))


class Demo:
    def __init__(self, program=None, language="en", extra=()):
        self.program = binary(program)
        self.port, self.claim = claim_port()
        self.code = "-".join("".join(secrets.choice(LETTERS) for _ in range(4)) for _ in range(4))
        self.folder = Path(tempfile.mkdtemp(prefix="coldplate-web-"))
        seed = self.folder / "seed"
        seed.mkdir()
        (seed / "engine.toml").write_text(f"[service.web]\non = true\nport = {self.port}\n")
        (seed / "accounts.json").write_text(json.dumps({"web-password": self.code}))
        (seed / "automation.json").write_text(json.dumps(automation()))
        home = self.folder / "home"
        (home / "run").mkdir(parents=True, mode=0o700)
        inside = "/home/demo"
        display = ("Xvfb :7 -screen 0 1280x800x24 -ac -noreset -nolisten tcp -nolisten local & "
                   "for turn in $(seq 100); do [ -S /tmp/.X11-unix/X7 ] && break; sleep 0.05; done; exec \"$@\"")
        window = ["/product/coldplate", "--demo", "--demo-config", "/seed/engine.toml", "--language", language, *extra]
        self.log = open(self.folder / "demo.log", "wb")
        self.process = subprocess.Popen(
            ["bwrap", "--unshare-all", "--share-net", "--die-with-parent", "--new-session", "--clearenv",
             "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--dir", "/tmp/.X11-unix", "--ro-bind", "/usr", "/usr", "--ro-bind", "/etc", "/etc",
             "--symlink", "usr/lib64", "/lib64", "--symlink", "usr/lib", "/lib", "--symlink", "usr/bin", "/bin",
             "--ro-bind", str(seed), "/seed", "--ro-bind", str(self.program), "/product/coldplate",
             "--ro-bind", str(ROOT), str(ROOT), "--bind", str(home), inside,
             "--setenv", "HOME", inside, "--setenv", "PATH", "/usr/bin", "--setenv", "LANG", "C.UTF-8",
             "--setenv", "XDG_RUNTIME_DIR", inside + "/run", "--setenv", "SLINT_BACKEND", "winit-software",
             "--setenv", "LIBGL_ALWAYS_SOFTWARE", "1", "--setenv", "DISPLAY", ":7",
             "--setenv", "__EGL_VENDOR_LIBRARY_FILENAMES", "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
             "--setenv", "__GLX_VENDOR_LIBRARY_NAME", "mesa", "--chdir", inside,
             "dbus-run-session", "--", "/usr/bin/sh", "-c", display, "sh", *window],
            stdout=self.log, stderr=subprocess.STDOUT, start_new_session=True)
        self.wait()

    def wait(self):
        end = time.monotonic() + 60
        while time.monotonic() < end:
            if self.process.poll() is not None:
                break
            try:
                with socket.create_connection(("127.0.0.1", self.port), timeout=0.5):
                    return
            except OSError:
                time.sleep(0.1)
        tail = (self.folder / "demo.log").read_text(errors="replace")[-2000:]
        self.close()
        raise SystemExit(f"the demo did not serve its web page:\n{tail}")

    def pid(self):
        for entry in Path("/proc").iterdir():
            if entry.name.isdigit():
                try:
                    words = (entry / "cmdline").read_bytes().split(b"\0")
                    environment = (entry / "environ").read_bytes()
                except OSError:
                    continue
                if words[0] == b"/product/coldplate" and b"HOME=/home/demo" in environment \
                        and str(self.port).encode() in self.listeners(entry):
                    return int(entry.name)
        return None

    def listeners(self, entry):
        inodes = set()
        for link in (entry / "fd").iterdir():
            try:
                target = os.readlink(link)
            except OSError:
                continue
            if target.startswith("socket:["):
                inodes.add(target[8:-1])
        ports = [str(int(row[1].split(":")[1], 16)) for row in
                 (line.split() for line in Path("/proc/net/tcp").read_text().splitlines()[1:])
                 if row[9] in inodes and row[3] == "0A"]
        return " ".join(ports).encode()

    def close(self):
        if self.process.poll() is None:
            os.killpg(self.process.pid, signal.SIGTERM)
            try:
                self.process.wait(10)
            except subprocess.TimeoutExpired:
                os.killpg(self.process.pid, signal.SIGKILL)
                self.process.wait()
        self.claim.close()
        self.log.close()
        shutil.rmtree(self.folder, ignore_errors=True)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
