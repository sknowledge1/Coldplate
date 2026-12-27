import argparse
import json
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


def questions(win):
    yes = "Confirm Pump Change"
    win.click("Curve controller", where=lambda n: n.role == "radio button")
    for number, answers, switched in (31, ["Cancel"], False), (32, [yes, "Cancel"], False), (33, [yes, yes], True):
        win.wait(yes, absent=True)
        switch = win.wait("Never go below the minimum", where=lambda n: n.role == "toggle button")
        win.click_node(win.wait("Minimum power in %", where=lambda n: n.role == "spin button"))
        win.x("key", "ctrl+a", "type", number)
        win.click_node(switch)
        for step, button in enumerate(answers):
            win.wait(r"[\s\S]*Pump output 7 [\s\S]*" + (r" 0\.00 %[\s\S]*" if step == 0 else rf" {number}\.00 %[\s\S]*"))
            win.dump(f"w-{number}-{step}")
            time.sleep(0.8)
            win.click(button)
            if step < len(answers) - 1:
                win.x("click", 1)
        win.wait(yes, absent=True)
        switch = win.wait("Never go below the minimum", where=lambda n: n.role == "toggle button")
        if bool({"pressed", "checked"} & set(switch.states)) != switched:
            raise AssertionError(f"the switch is wrong after {number}")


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


def wait_until_steady(win, timeout=8):
    until, before, same = time.monotonic() + timeout, None, 0
    while same < 3 and time.monotonic() < until:
        now = [n.key for n in win.nodes()]
        before, same = now, same + 1 if now == before else 0
        time.sleep(0.25)


def session(options):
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
            if options.curve:
                curve(win, options.language)
            elif options.questions:
                questions(win)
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
    mode.add_argument("--questions", action="store_true", help="click a switch after typing a number for a pump")
    mode.add_argument("--service", action="store_true", help="use coldplated with two simulated farbwerk 360s")
    args = parser.parse_args()
    if ((args.curve or args.questions) and args.page is not None) or (args.service and (args.fan or args.page is not None)):
        parser.error("the selected workflow sets its own page and device")
    args.page = args.page or ("rgbpx" if args.service else "fans")
    if args.live and (args.curve or args.questions or args.service):
        parser.error("live preview requires an interactive demo")
    if args.curve:
        args.fan = args.fan or 8
    if args.questions:
        args.fan, args.language, args.size = 7, "en", "1600x2200"
    home = proof.home()
    if not home or not (home.parent / "customer_uses/journeys/box.py").is_file():
        parser.error("the local isolated desktop harness is required")
    sys.path.insert(0, str(home.parent / "customer_uses"))
    from journeys.box import sandbox
    from scenarios.rig import Rig, digest, require
    from parity.worktree import identity

    root = proof.ROOT
    binary = root / ("target/live/debug/coldplate" if args.live else "target/debug/coldplate")
    if not binary.is_file() or binary.resolve() != binary:
        how = "" if args.live else " with COLDPLATE_CARGO_LIVE=0"
        parser.error(f"build the window first{how}, expected {binary}")
    if args.service and not (root / "target/debug/coldplated").is_file():
        parser.error("build coldplate-engine first")
    runs = home.parent / "demo"
    runs.mkdir(exist_ok=True)
    folder = Path(tempfile.mkdtemp(dir=runs, prefix="demo-"))
    print(folder, flush=True)
    meta = dict(source=identity(root), window=digest(binary), options=vars(args))
    start = time.monotonic()
    with Rig(root, folder / "sim", "farbwerk") if args.service else nullcontext() as rig:
        if rig:
            meta["service"] = rig.sha
        (folder / "run.json").write_text(json.dumps(meta, indent=2))
        with sandbox(binary, folder / "window", rig) as cmd:
            if args.live:
                for directory in ("crates", "assets", "lang"):
                    cmd.extend(["--ro-bind", root / directory, root / directory])
                cmd.extend(["--setenv", "SLINT_LIVE_PREVIEW", "1"])
            subprocess.run([*cmd, "--ro-bind", Path(__file__).resolve(), "/suite/demo.py",
                            "python3", "-Bu", "-c", "import demo; demo.run_session()",
                            json.dumps(vars(args))], check=True, timeout=600)
    if args.live:
        print("Live session ended. Rebuild and rerun without --live to verify the change.")
        return
    require(meta["window"] == digest(binary) and identity(root) == meta["source"], "binary or source changed")
    (folder / "finished.json").write_text(json.dumps(meta, indent=2))
    print(f"Finished in {time.monotonic()-start:.2f} s")


def run_session():
    session(argparse.Namespace(**json.loads(sys.argv[1])))


if __name__ == "__main__":
    main()
