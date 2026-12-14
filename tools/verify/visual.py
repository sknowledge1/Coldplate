import argparse
import hashlib
import json
import re
import subprocess
import sys
import tempfile
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageGrab, ImageStat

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
                           "Reading the aquaero settings")) for row in rows)


def snapshot(binary, path, args, session, atspi):
    with tempfile.TemporaryDirectory() as home, session(home, size="1400x920", atspi=True) as desk:
        env = desk.env()
        env.pop("NO_AT_BRIDGE", None)
        env.update(HOME=home, XDG_CONFIG_HOME=home, XDG_CACHE_HOME=home, XDG_DATA_HOME=home,
                   COLDPLATE_FOLDER=home, SLINT_BACKEND="winit-software", LANG="C.UTF-8")
        command = [str(binary.resolve()), "--demo", "--language", "en", *args]
        proc = subprocess.Popen(command, env=env, stdin=subprocess.DEVNULL)
        try:
            window = desk.window_id(proc.pid)
            if not window:
                raise RuntimeError(f"window unavailable for {path.name}")
            desk.xdotool("windowmove", window, 0, 0, "windowsize", window, 1400, 920,
                         "windowfocus", window, "mousemove", 1399, 919).check_returncode()
            deadline = time.monotonic() + 60
            while proc.poll() is None and time.monotonic() < deadline:
                time.sleep(0.45)
                nodes = atspi.read_tree(desk) or []
                rows = [list(n.key) for n in nodes if n.visible_in(1400, 920)]
                if not ready(rows, DEVICES.get(path.name.partition("-")[0])):
                    continue
                frame = ImageGrab.grab(xdisplay=desk.display)
                if max(ImageStat.Stat(frame.crop((345, 60, 1390, 910))).stddev) < 4:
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


def capture(binary, output, pages, jobs=1):
    private = proof.home()
    if private is None or not (private.parent / "customer_uses/lib/xdrive.py").exists():
        raise RuntimeError("capture requires the local isolated desktop harness")
    sys.path.insert(0, str(private.parent / "customer_uses"))
    from lib import atspi
    from lib.xdrive import XSession
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    with ThreadPoolExecutor(max_workers=jobs) as workers:
        pending = []
        for page in pages:
            match = re.fullmatch(r"(?:(\d+)-)?([a-z][a-z0-9-]*)", page)
            if not match:
                raise ValueError(page)
            extra = ["--other", match[1]] if match[1] else []
            for theme in THEMES:
                path = output / f"{page}-{theme}.png"
                args = ["--page", match[2], *extra, "--design", theme]
                pending.append(workers.submit(snapshot, binary, path, args, XSession, atspi))
        for task in pending:
            task.result()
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


def compare(before, after, marked, old=None, new=None, expected=()):
    result = {"issues": [], "regions": []}
    issues = result["issues"]
    with Image.open(before) as first, Image.open(after) as last:
        a, b = first.convert("RGBA"), last.convert("RGBA")
    if a.size != b.size:
        issues.append("window size changed")
        return result
    if all(low == high for low, high in b.getextrema()):
        issues.append("blank frame")
    if old is not None or new is not None:
        if old is None or new is None:
            issues.append("missing accessibility data")
        else:
            issues.extend(sorted(layout(new, b.size) - layout(old, a.size)))
            left, right = controls(old), controls(new)
            for key in sorted(left.keys() - right.keys()):
                issues.append(f"missing control {key}")
            for key in sorted(left.keys() & right.keys()):
                if left[key] != right[key]:
                    issues.append(f"alignment or size changed {key}")
    bands = ImageChops.difference(a, b).split()
    mask = bands[0]
    for band in bands[1:]:
        mask = ImageChops.lighter(mask, band)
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
        mask.paste(0, (x+1, y+1, x+w-1, y+h-1))
    if mask.getbbox():
        result["regions"] = sorted(boxes(mask))
        issues.append("unexpected pixels or colours")
        draw = ImageDraw.Draw(b)
        for region in result["regions"]:
            draw.rectangle(region, outline="#ff0077", width=2)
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


def review(base, candidate, output, pages, release=False):
    if len({path.resolve() for path in (candidate, base, output)}) != 3:
        raise ValueError("use distinct input and output directories")
    if any(not re.fullmatch(r"(?:\d+-)?[a-z][a-z0-9-]*", p) for p in pages):
        raise ValueError("invalid page")
    output.mkdir(mode=0o700, parents=True, exist_ok=True)
    results = {}
    duplicates = repeated(candidate, pages)
    for page in pages:
        for theme in THEMES:
            name = f"{page}-{theme}"
            old, new = (folder / (name + ".png") for folder in (base, candidate))
            marked = output / new.name
            marked.unlink(missing_ok=True)
            if not new.is_file() or not old.is_file():
                results[name] = {"issues": ["missing capture" if not new.is_file() else "new page"]}
                continue
            rules = load(base / (name + ".expect.json"), {})
            previous, current = (load(folder / (name + ".json")) for folder in (base, candidate))
            result = compare(old, new, marked, previous, current, rules.get("labels", []))
            if name in duplicates:
                result["issues"].append(f"duplicate of {duplicates[name]}")
            for anchor in rules.get("scroll_to", []):
                if anchor not in visible(current):
                    result["issues"].append(f"scroll target unreachable {anchor}")
            if release:
                result["issues"].append("full release review")
            results[name] = result
    (output / "review.json").write_text(json.dumps(results, indent=2))
    return [name for name, result in results.items() if result["issues"]]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Capture demo pages or compare both themes with approved snapshots.")
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--capture", type=Path, metavar="BINARY")
    parser.add_argument("--base", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--page", action="append")
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--jobs", type=int, default=1)
    args = parser.parse_args()
    pages = PAGES if args.release else args.page or PAGES
    if args.jobs < 1 or any(not re.fullmatch(r"(?:\d+-)?[a-z][a-z0-9-]*", p) for p in pages):
        parser.error("invalid job count or page")
    if args.capture:
        capture(args.capture, args.candidate, pages, args.jobs)
    if args.base and args.output:
        pending = review(args.base, args.candidate, args.output, pages, args.release)
        print(2 * len(pages), "snapshots,", len(pending), "need review")
        raise SystemExit(int(bool(pending)))
    if not args.capture or args.base or args.output:
        parser.error("use --capture or supply both --base and --output")
