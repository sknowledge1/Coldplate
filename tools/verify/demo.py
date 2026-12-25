import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from contextlib import nullcontext
from pathlib import Path


def control(win, selector):
    role, sep, label = selector.partition("|")
    if not sep:
        label, role = role, ""
    if not label:
        raise ValueError("give a control label")
    return win.wait(re.escape(label), where=lambda n: not role or n.role == role)


def curve(win, language):
    mode, source = ("Kurvenregler", "Reglerquelle") if language == "de" else ("Curve controller", "Controller source")
    win.click(mode, where=lambda n: n.role == "radio button")

    def picker():
        win.click_node(control(win, "combo box|" + source))

    def probe(label, selected=False):
        node = win.wait(label + ", .*", where=lambda n: n.role == "list item")
        if selected and "selected" not in node.states:
            raise AssertionError(label + " was not selected")
        return node

    def closed():
        win.wait("Water Temperature, .*", absent=True, where=lambda n: n.role == "list item")

    picker()
    win.click_node(probe("Sensor 2"))
    closed()
    win.dump("w-curve")
    picker()
    probe("Sensor 2", selected=True)
    win.dump("w-source")
    win.key("Escape")
    closed()
    picker()
    probe("Sensor 2", selected=True)
    win.click_node(probe("Water Temperature"))
    closed()
    win.dump("w-picked")
    picker()
    probe("Water Temperature", selected=True)
    win.dump("w-reopened")


def drive(win, stream):
    for line in stream:
        op, _, value = line.strip().partition(" ")
        if op == "quit":
            return
        if op == "list":
            for node in win.nodes():
                if value.casefold() in (node.name or node.text or "").casefold():
                    print(node.key, node.text, node.states)
        elif op == "click":
            win.click_node(control(win, value))
        elif op == "wait":
            control(win, value)
        elif op == "key" and re.fullmatch(r"[a-zA-Z0-9_+ ]+", value):
            win.key(*value.split())
        elif op == "shot" and re.fullmatch(r"[a-zA-Z0-9_-]{1,64}", value):
            win.dump(value)
        else:
            raise ValueError("use list, click, wait, key, shot or quit")
        print("ok", flush=True)


def dismiss_tray(win, de):
    message = "Kein Symbol im Systemabschnitt" if de else "No Tray Icon"
    close = "Schließen" if de else "Close"
    if any(n.name == message for n in win.nodes()):
        title = control(win, "label|" + message)
        win.click(close, where=lambda n: n.role == "button" and title.y <= n.centre[1] < title.y + title.h)
        win.wait(message, absent=True)


def brightness(win, language, phase):
    de = language == "de"
    slider = "Helligkeit an allen Ausgängen" if de else "Brightness on all outputs"
    restore = "Vorherigen Stand wiederherstellen" if de else "Restore Previous"
    before, after = ("49[.,]8 %", "80[.,]0 %") if phase == "undo" else ("80[.,]0 %", "49[.,]8 %")
    win.wait(before, timeout=20)
    dismiss_tray(win, de)
    win.dump("opened")
    if phase == "verify":
        return
    if phase == "save":
        win.click_node(control(win, "slider|" + slider))
    else:
        win.click_node(control(win, "button|" + restore))
    win.click("Änderungen prüfen" if de else "Review Changes", where=lambda n: n.role == "button")
    win.wait(".*" + before + " → " + after)
    win.dump("review")
    win.click("Auf dem Gerät speichern" if de else "Save to Device")
    win.wait("Änderungen übernommen[.]" if de else "Changes applied[.]", timeout=20)
    win.wait(after)
    win.dump("saved")


def wait_until_steady(win, timeout=8):
    until, before, same = time.monotonic() + timeout, None, 0
    while same < 3 and time.monotonic() < until:
        now = [n.key for n in win.nodes()]
        before, same = now, same + 1 if now == before else 0
        time.sleep(0.25)


def session(options, phase):
    from journeys import window
    from journeys.window import OUT, Window, XSession

    if Path("/sys").exists() or list(Path("/dev").glob("hidraw*")) or Path("/dev/bus/usb").exists():
        raise RuntimeError("device isolation failed")
    socket = Path("/sim/service")
    if socket.is_socket() != options.service:
        raise RuntimeError("expected only the selected simulator")
    args = ["--design", options.theme, "--language", options.language, "--page", options.page]
    if options.service:
        args += ["--other", "2"]
    else:
        args.append("--demo")
        if options.fan:
            args += ["--fan", str(options.fan)]
    window.SIZE = tuple(map(int, options.size.split("x")))
    with XSession(OUT, size=options.size, atspi=True) as desktop:
        proc = desktop.start_window("/product", args, "/tmp/home", socket=socket if options.service else None,
                                    extra_env={"SLINT_BACKEND": "winit-femtovg", "COLDPLATE_STATIC_DEMO": "1"})
        win = Window(desktop, proc)
        try:
            win.focus()
            win.wait("Overview Pages|Übersichtsseiten", where=lambda n: n.role == "list item", timeout=20)
            if not options.service:
                wait_until_steady(win)
            print("ready", flush=True)
            if options.round_trip:
                brightness(win, options.language, phase)
            elif options.curve:
                curve(win, options.language)
            else:
                drive(win, sys.stdin)
            win.alive()
        except Exception:
            win.diagnose()
            raise
        finally:
            win.finished.set()
            win.thread.join(2)
            if proc.poll() is None:
                proc.terminate()
                proc.wait(5)
            (OUT / "stderr.log").write_bytes(Path("/tmp/home/window.stderr").read_bytes()[-65536:])


def size(text):
    if not re.fullmatch(r"[1-9]\d{2,3}x[1-9]\d{2,3}", text):
        raise argparse.ArgumentTypeError("give the width and height, such as 1600x2200")
    return text


def main():
    import proof

    parser = argparse.ArgumentParser(description="Drive a disposable Coldplate window from standard input.")
    parser.add_argument("--theme", choices=("light", "dark"), default="light")
    parser.add_argument("--language", choices=("en", "de"), default="en")
    parser.add_argument("--page")
    parser.add_argument("--size", type=size, default="1600x1100", help="window size, taller to see a long page whole")
    parser.add_argument("--live", action="store_true", help="follow Slint edits in an interactive demo")
    parser.add_argument("--fan", type=int, choices=range(1, 9))
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--curve", action="store_true", help="exercise the OCTO curve source picker")
    mode.add_argument("--service", action="store_true", help="use coldplated with two simulated farbwerk 360s")
    mode.add_argument("--round-trip", action="store_true", help="save and undo farbwerk brightness across restarts")
    args = parser.parse_args()
    args.service = args.service or args.round_trip
    if (args.curve and args.page is not None) or (args.service and (args.fan or args.page is not None)):
        parser.error("the selected workflow sets its own page and device")
    args.page = args.page or ("rgbpx" if args.service else "fans")
    if args.live and (args.curve or args.service):
        parser.error("live preview requires an interactive demo")
    if args.curve:
        args.fan = args.fan or 8
    home = proof.home()
    if not home or not (home.parent / "customer_uses/journeys/box.py").is_file():
        parser.error("the local isolated desktop harness is required")
    sys.path.insert(0, str(home.parent / "customer_uses"))
    from journeys.box import sandbox
    from scenarios.rig import Rig, digest, require
    from scenarios.models import seal
    from parity.worktree import identity

    root = proof.ROOT
    binary = root / ("target/live/debug/coldplate" if args.live else "target/debug/coldplate")
    if not binary.is_file() or binary.resolve() != binary:
        how = "" if args.live else " with COLDPLATE_CARGO_LIVE=0"
        parser.error(f"build the window first{how}, expected {binary}")
    if args.service and not (root / "target/debug/coldplated").is_file():
        parser.error("build coldplate-engine first")
    folder = Path(tempfile.mkdtemp(dir=home.parent, prefix="demo-"))
    print(folder, flush=True)
    meta = dict(source=identity(root), window=digest(binary), options=vars(args))
    start = time.monotonic()
    with Rig(root, folder / "sim", "farbwerk") if args.service else nullcontext() as rig:
        if rig:
            meta["service"] = rig.sha
        (folder / "run.json").write_text(json.dumps(meta, indent=2))
        for phase in (("save", "undo", "verify") if args.round_trip else ("window",)):
            with sandbox(binary, folder / phase, rig) as cmd:
                if args.live:
                    for directory in ("crates", "assets", "lang"):
                        cmd.extend(["--ro-bind", root / directory, root / directory])
                    cmd.extend(["--setenv", "SLINT_LIVE_PREVIEW", "1"])
                subprocess.run([*cmd, "--ro-bind", Path(__file__).resolve(), "/suite/demo.py",
                                "python3", "-Bu", "-c", "import demo; demo.run_session()",
                                json.dumps(vars(args)), phase], check=True, timeout=600)
            if args.round_trip:
                expected = bytearray(rig.initial[5])
                expected[16] = 127 if phase == "save" else 204
                rig.check({5: seal(expected)})
                transfers = [event["type"] for event in rig.transfers(5)]
                require(not rig.transfers(4), "write to the other controller")
                count = 1 if phase == "save" else 2
                require(transfers == ["hid.write", "hid.save"] * count, "unexpected write sequence")
                print(phase, "both reports verified", flush=True)
                if phase != "verify":
                    rig.restart()
    if args.live:
        print("Live session ended. Rebuild and rerun without --live to verify the change.")
        return
    require(meta["window"] == digest(binary) and identity(root) == meta["source"], "binary or source changed")
    (folder / "finished.json").write_text(json.dumps(meta, indent=2))
    print(f"Finished in {time.monotonic()-start:.2f} s")


def run_session():
    session(argparse.Namespace(**json.loads(sys.argv[1])), sys.argv[2])


if __name__ == "__main__":
    main()
