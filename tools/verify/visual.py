import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageGrab, ImageStat

import acceleration
import proof

DEVICES = {"1": "LEAKSHIELD", "2": "aquaero 6", "3": "QUADRO", "4": "D5 NEXT",
           "5": "high flow NEXT", "6": "farbwerk 360", "8": "aquastream XT"}
PAGES = """fans sensors profiles alarms rgbpx system service 1-other-device 2-controllers
2-targets 2-presets 2-fans 3-fans 3-sensors 3-rgbpx 3-names 3-system 4-fans 4-pump
4-rgbpx 4-alarms 5-rgbpx 5-names 5-system 6-rgbpx 8-other-device""".split()
THEMES = ("light", "dark")
ACTIONS = {"button", "toggle button", "check box", "radio button", "combo box", "entry", "slider"}


def ready(rows, device=None):
    if not rows or rows[0][:6] != ["frame", "Coldplate", 0, 0, 1400, 920]:
        return False
    if device and not any(role == "label" and x > 330 and y == 0 and text.startswith(device)
                          for role, text, x, y, *_ in rows):
        return False
    return any(row[1].startswith("LEAKSHIELD") for row in rows) and not any(
        row[1].startswith(("Waiting for the Coldplate service", "Reading the QUADRO settings",
                           "Reading the aquaero settings", "Warten auf den Coldplate-Dienst",
                           "Die Einstellungen des QUADRO werden gelesen",
                           "Die Einstellungen des aquaero werden gelesen")) for row in rows)


def structure(rows):
    return [(role, name if role in ACTIONS else None, *box)
            for role, name, *box in rows]


def capture_clock():
    library = os.environ.get("COLDPLATE_FAKETIME_LIB")
    if library:
        path = Path(library).resolve()
    else:
        tool = shutil.which("faketime")
        prefix = Path(tool).resolve().parents[1] if tool else Path("/usr")
        paths = (prefix / lib / "faketime/libfaketime.so.1" for lib in ("lib", "lib64", "lib/x86_64-linux-gnu"))
        path = next((p for p in paths if p.is_file()), None)
    if not path or not path.is_file():
        print("No libfaketime. Check dates, read times and sensor values manually.", file=sys.stderr)
        return {}
    return dict(LD_PRELOAD=str(path), FAKETIME="2026-01-02 12:34:56", FAKETIME_DONT_FAKE_MONOTONIC="1",
                FAKETIME_DISABLE_SHM="1", TZ="UTC")


def snapshot(binary, path, args, session, atspi, language="en", clock=None):
    with tempfile.TemporaryDirectory() as home, session(home, size="1400x920", atspi=True) as desk:
        env = desk.env()
        env.pop("NO_AT_BRIDGE", None)
        env.update(HOME=home, XDG_CONFIG_HOME=home, XDG_CACHE_HOME=home, XDG_DATA_HOME=home,
                   COLDPLATE_FOLDER=home, COLDPLATE_STATIC_DEMO="1", SLINT_BACKEND="winit-software", LANG="C.UTF-8")
        if clock:
            preload = env.get("LD_PRELOAD")
            env.update(clock)
            if preload:
                env["LD_PRELOAD"] += ":" + preload
        command = [str(binary.resolve()), "--demo", "--language", language, *args]
        proc = subprocess.Popen(command, env=env, stdin=subprocess.DEVNULL)
        try:
            window = desk.window_id(proc.pid)
            if not window:
                raise RuntimeError(f"window unavailable for {path.name}")
            desk.xdotool("windowmove", window, 0, 0, "windowsize", window, 1400, 920,
                         "windowfocus", window, "mousemove", 1399, 919).check_returncode()
            deadline = time.monotonic() + 60
            device = DEVICES.get(path.name.partition("-")[0])
            candidate = None
            while proc.poll() is None and time.monotonic() < deadline:
                if candidate is None:
                    time.sleep(0.45)
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    break
                nodes = atspi.read_tree(desk, timeout=min(10, remaining)) or []
                rows = [list(n.key) for n in nodes if n.visible_in(1400, 920)]
                if any(n.role == "error" for n in nodes) or not ready(rows, device):
                    candidate = None
                    continue
                if candidate is None or structure(rows) != structure(candidate):
                    candidate = rows
                    matches = 1
                    continue
                matches += 1
                if matches < 3:
                    continue
                if time.monotonic() >= deadline:
                    break
                frame = ImageGrab.grab(xdisplay=desk.display)
                if max(ImageStat.Stat(frame.crop((345, 60, 1390, 910))).stddev) < 4:
                    candidate = None
                    continue
                frame.save(path)
                path.with_suffix(".json").write_text(json.dumps(rows))
                print("Captured", path.stem, flush=True)
                return
            raise RuntimeError(f"demo did not finish loading {path.name}")
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def capture(binary, output, pages, jobs=1, language="en"):
    private = proof.home()
    if private is None or not (private.parent / "customer_uses/lib/xdrive.py").exists():
        raise RuntimeError("capture requires the local isolated desktop harness")
    sys.path.insert(0, str(private.parent / "customer_uses"))
    from lib import atspi
    from lib.xdrive import XSession
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    clock = None
    with ThreadPoolExecutor(max_workers=jobs) as workers:
        pending = []
        for page in pages:
            match = re.fullmatch(r"(?:(\d+)-)?([a-z][a-z0-9-]*)", page)
            if not match:
                raise ValueError(page)
            extra = ["--other", match[1]] if match[1] else []
            timed = page == "profiles" or match[1] in ("2", "3", "8")
            if timed and clock is None:
                clock = capture_clock()
            for theme in THEMES:
                path = output / f"{page}-{theme}.png"
                args = ["--page", match[2], *extra, "--design", theme]
                times = clock if timed else None
                pending.append(workers.submit(snapshot, binary, path, args, XSession, atspi, language, times))
        for task in pending:
            task.result()
    for page in pages:
        light, dark = (controls(load(output / f"{page}-{theme}.json")) for theme in THEMES)
        if light != dark:
            raise RuntimeError(f"controls differ between themes on {page} ({language})")
    duplicates = repeated(output, pages)
    if duplicates:
        raise RuntimeError(f"duplicate captures {duplicates}")


def repeated(folder, pages):
    seen, duplicates = {}, {}
    for page in pages:
        for theme in THEMES:
            name = f"{page}-{theme}"
            path = folder / (name + ".png")
            if path.exists():
                key = hashlib.sha256(path.read_bytes()).digest()
                other = seen.setdefault(key, name)
                if other != name:
                    duplicates[name] = other
                    duplicates[other] = name
    return duplicates


def boxes(mask, step=24):
    width, height = mask.size
    cells = {(x, y) for y in range(0, height, step) for x in range(0, width, step)
             if mask.crop((x, y, x+step, y+step)).getbbox()}
    yield from regions(cells, width, height, step)


def regions(cells, width, height, step):
    while cells:
        pending = [cells.pop()]
        area = []
        while pending:
            x, y = pending.pop()
            area.append((x, y))
            for other in ((x+step, y), (x-step, y), (x, y+step), (x, y-step)):
                if other in cells:
                    cells.remove(other)
                    pending.append(other)
        xs, ys = zip(*area)
        yield min(xs), min(ys), min(max(xs)+step, width), min(max(ys)+step, height)


class Diff:
    def __init__(self, session, startup=None):
        self.session = session
        self.startup = startup
        self.kernel = None
        self.gpu_frames = 0
        self.cpu_frames = 0
        self.writer = None
        self.pending = None

    def ready(self):
        if self.startup and self.startup.done():
            self.session = self.startup.result()
            self.startup = None
        return self.session.card is not None

    def flush(self):
        if self.pending:
            self.pending.result()
            self.pending = None

    def save(self, image, path):
        self.flush()
        if self.writer:
            self.pending = self.writer.submit(image.save, path)
        else:
            image.save(path)

    def scan(self, a, b, step=24):
        card = self.session.card
        if card and a.width * a.height <= 16 * 1024**2:
            try:
                self.session.check()
                if self.kernel is None:
                    self.kernel = card.program(Path(__file__).with_name("tiles.cl").read_bytes())
                    test = card.tiles(self.kernel, bytes(8), bytes(7) + b"\1", 2, 1, 1)
                    if list(test) != [0, 7]:
                        raise RuntimeError("GPU pixel self-test failed")
                flags = card.tiles(self.kernel, a.tobytes("raw", "RGBA"), b.tobytes("raw", "RGBA"),
                                   a.width, a.height, step)
                stride = (a.width+step-1)//step
                if len(flags) != stride * ((a.height+step-1)//step):
                    raise RuntimeError("Wrong GPU tile count")
                cells = set()
                blank = True
                for index, flag in enumerate(flags):
                    if flag >> 2 != index:
                        raise RuntimeError("Incomplete GPU pixel comparison")
                    if flag & 2:
                        blank = False
                    if flag & 1:
                        cells.add((index % stride * step, index // stride * step))
                self.gpu_frames += 1
                return sorted(regions(cells, a.width, a.height, step)), blank
            except acceleration.UNAVAILABLE as error:
                self.session.disable(error)
        elif card:
            self.session.disable(RuntimeError("Frame exceeds the GPU pixel limit"))
        self.cpu_frames += 1
        return cpu_scan(a, b, step)


def cpu_scan(a, b, step=24):
    bands = ImageChops.difference(a, b).split()
    mask = bands[0]
    for band in bands[1:]:
        mask = ImageChops.lighter(mask, band)
    changed = sorted(boxes(mask, step)) if mask.getbbox() else []
    return changed, all(low == high for low, high in b.getextrema())


def controls(rows):
    counts = Counter()
    result = {}
    for role, name, x, y, w, h, *_ in rows:
        if role not in ACTIONS or w <= 0 or h <= 0:
            continue
        key = (role, name)
        counts[key] += 1
        result[(*key, counts[key])] = (x, y, x+w, y+h)
    return result


def layout(rows, size):
    width, height = size
    items = controls(rows)
    issues = set()
    seen = []
    for key, rect in items.items():
        x, y, r, b = rect
        if x < 0 or y < 0 or r > width or b > height:
            issues.add(f"outside viewport {key}")
        for other, (xx, yy, rr, bb) in seen:
            if min(r, rr)-max(x, xx) > 2 and min(b, bb)-max(y, yy) > 2:
                issues.add(f"overlap {other} {key}")
        seen.append((key, rect))
    return issues


def compare(before, after, marked, old=None, new=None, expected=(), diff=None):
    result = {"issues": [], "regions": []}
    issues = result["issues"]
    with Image.open(before) as first, Image.open(after) as last:
        if (diff and diff.ready() and first.mode == last.mode == "RGB"
                and "transparency" not in first.info and "transparency" not in last.info):
            first.load()
            last.load()
            a, b = first, last
        else:
            a, b = first.convert("RGBA"), last.convert("RGBA")
    if a.size != b.size:
        issues.append("window size changed")
        return result
    if old is not None or new is not None:
        if old is None or new is None:
            issues.append("missing accessibility data")
        else:
            issues.extend(sorted(layout(new, b.size) - layout(old, a.size)))
            left, right = controls(old), controls(new)
            for key in sorted(left.keys() - right.keys()):
                issues.append(f"missing control {key}")
            for key in sorted(right.keys() - left.keys()):
                issues.append(f"added control {key}")
            for key in sorted(left.keys() & right.keys()):
                if left[key] != right[key]:
                    issues.append(f"alignment or size changed {key}")
    for label in expected:
        x, y, w, h = label["box"]
        if x < 0 or y < 0 or w <= 2 or h <= 2 or x+w > b.width or y+h > b.height:
            issues.append("text outside viewport")
            continue
        if label["measured_width"] > w or label["measured_height"] > h:
            issues.append("clipped text")
            continue
        if not any(row[1] == label["text"] and row[2:6] == label["box"] for row in new or []):
            issues.append("unconfirmed text change")
            continue
        interior = (x+1, y+1, x+w-1, y+h-1)
        a.paste(b.crop(interior), interior)
    result["regions"], blank = diff.scan(a, b) if diff else cpu_scan(a, b)
    if blank:
        issues.insert(0, "blank frame")
    if result["regions"]:
        issues.append("unexpected pixels or colours")
        if b.mode != "RGBA":
            b = b.convert("RGBA")
        draw = ImageDraw.Draw(b)
        for region in result["regions"]:
            draw.rectangle(region, outline="#ff0077", width=2)
        if diff:
            diff.save(b, marked)
        else:
            b.save(marked)
    return result


def load(path, default=None):
    return json.loads(path.read_text()) if path.is_file() else default


def visible(rows):
    if not rows:
        return set()
    bounds = next((row[2:6] for row in rows if row[0] == "frame"), None)
    if not bounds:
        return set()
    left, top, width, height = bounds
    return {name for _, name, x, y, w, h, *_ in rows if w > 0 and h > 0 and x >= left and y >= top
            and x + w <= left + width and y + h <= top + height}


def review(base, candidate, output, pages, release=False, backend="auto"):
    with ExitStack() as stack, ThreadPoolExecutor(max_workers=1) as startup:
        session = acceleration.Session(backend)
        if backend == "auto" and len(pages) >= 8:
            diff = Diff(acceleration.Session("cpu"), startup.submit(stack.enter_context, session))
        else:
            diff = Diff(stack.enter_context(session))
        pending = review_frames(base, candidate, output, pages, release, diff)
        if diff.startup:
            diff.startup.result()
        if backend != "cpu":
            reason = f" ({session.reason})" if session.reason else ""
            print(f"Pixel comparison: {diff.gpu_frames} GPU, {diff.cpu_frames} CPU{reason}", file=sys.stderr)
        return pending


def review_frames(base, candidate, output, pages, release, diff):
    if len({path.resolve() for path in (candidate, base, output)}) != 3:
        raise ValueError("use distinct input and output directories")
    if any(not re.fullmatch(r"(?:\d+-)?[a-z][a-z0-9-]*", p) for p in pages):
        raise ValueError("invalid page")
    output.mkdir(mode=0o700, parents=True, exist_ok=True)
    with ThreadPoolExecutor(max_workers=1) as writer:
        diff.writer = writer
        try:
            results = compare_pages(base, candidate, output, pages, release, diff)
            diff.flush()
        finally:
            diff.writer = None
    (output / "review.json").write_text(json.dumps(results, indent=2))
    return [name for name, result in results.items() if result["issues"]]


def compare_pages(base, candidate, output, pages, release, diff):
    results = {}
    duplicates = repeated(candidate, pages)
    for page in pages:
        for theme in THEMES:
            name = f"{page}-{theme}"
            old, new = (folder / (name + ".png") for folder in (base, candidate))
            marked = output / new.name
            if name in results:
                diff.flush()
            marked.unlink(missing_ok=True)
            if not new.is_file() or not old.is_file():
                results[name] = {"issues": ["missing capture" if not new.is_file() else "new page"]}
                continue
            rules = load(base / (name + ".expect.json"), {})
            previous, current = (load(folder / (name + ".json")) for folder in (base, candidate))
            result = compare(old, new, marked, previous, current, rules.get("labels", []), diff)
            if name in duplicates:
                result["issues"].append(f"duplicate of {duplicates[name]}")
            for anchor in rules.get("scroll_to", []):
                if anchor not in visible(current):
                    result["issues"].append(f"scroll target unreachable {anchor}")
            if release:
                result["issues"].append("full release review")
            results[name] = result
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Capture demo pages or compare both themes with approved snapshots.")
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--capture", type=Path, metavar="BINARY")
    parser.add_argument("--with-german", action="store_true", help="Also capture German views under candidate/de")
    parser.add_argument("--base", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--page", action="append")
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--backend", choices=("auto", "cpu", "gpu"), default="auto",
                        help="Compare pixels on an idle GPU or on the CPU. Defaults to auto")
    args = parser.parse_args()
    pages = PAGES if args.release else args.page or PAGES
    if args.jobs < 1 or any(not re.fullmatch(r"(?:\d+-)?[a-z][a-z0-9-]*", p) for p in pages):
        parser.error("invalid job count or page")
    if args.with_german and not args.capture:
        parser.error("--with-german requires --capture")
    if args.capture:
        capture(args.capture, args.candidate, pages, args.jobs)
        if args.with_german:
            capture(args.capture, args.candidate / "de", pages, args.jobs, "de")
    if args.base and args.output:
        try:
            pending = review(args.base, args.candidate, args.output, pages, args.release, args.backend)
        except RuntimeError as error:
            parser.error(str(error))
        print(2 * len(pages), "snapshots,", len(pending), "need review")
        raise SystemExit(int(bool(pending)))
    if not args.capture or args.base or args.output:
        parser.error("use --capture or supply both --base and --output")
