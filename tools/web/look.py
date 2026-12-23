import argparse
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench
import browser
import serve

VIEWS = {"fans": "#/fans", "curve": "#/fans/octo/1", "follow": "#/fans/octo/3", "preset": "#/fans/octo/5", "target": "#/fans/octo/6", "pump": "#/fans/octo/7", "sensors": "#/sensors", "sensor": "#/sensors/octo/sensor1", "profiles": "#/profiles", "global": "#/global"}
OTHERS = {"fans": "#/fans", "sensors": "#/sensors", "global": "#/global"}
WIDER = """((width) => [...document.querySelectorAll("body *")].filter((e) => {
    const b = e.getBoundingClientRect();
    const cut = (p) => p !== document.body && (getComputedStyle(p).overflowX !== "visible" || p.parentElement && cut(p.parentElement));
    return b.width && b.right > width + 1 && getComputedStyle(e).visibility !== "hidden" && !cut(e.parentElement);
}).slice(0, 3).map((e) => e.className || e.tagName).join(", "))"""


def take(chrome, live, folder, size, theme, views, name):
    page = chrome.page(size, theme)
    page.open(f"http://127.0.0.1:{live.port}/#{live.password}")
    page.until("S.online && S.topics.live && S.topics.devices")
    found = []
    for view, address in views.items():
        page.js(f"location.hash = {address!r}")
        time.sleep(1.2)
        page.shot(folder / f"{name}-{view}-{size}-{theme}.png")
        if wide := page.js(f"{WIDER}({page.width})"):
            found.append(f"{name} {view} {size} {theme}: wider than the screen: {wide}")
    found += [f"{size} {theme}: {problem}" for problem in page.problems]
    page.close()
    return found


def main():
    parser = argparse.ArgumentParser(description="Takes pictures of the web page in every size and theme, from the source files, "
                                                 "with a demo device behind it. Reports console errors and anything wider than the screen.")
    parser.add_argument("--program", help="the window's binary; the newest build if left out")
    parser.add_argument("--chrome", help="a Chrome or Chromium")
    parser.add_argument("--language", default="en")
    parser.add_argument("--sizes", default="phone,laptop", help=", ".join(browser.SIZES))
    parser.add_argument("--themes", default="dark,light")
    parser.add_argument("--views", help="some of: " + ", ".join({**VIEWS, **OTHERS}))
    parser.add_argument("--devices", default="octo", help="one or more sets of simulated devices: " + ", ".join(bench.SETS))
    parser.add_argument("--out", type=Path, help="a folder for the pictures")
    options = parser.parse_args()
    folder = options.out or Path(tempfile.mkdtemp(prefix="coldplate-look-"))
    folder.mkdir(parents=True, exist_ok=True)
    jobs = [(size, theme) for size in options.sizes.split(",") for theme in options.themes.split(",")]
    results = []
    with browser.Browser(options.chrome) as chrome, ThreadPoolExecutor(4) as pool:
        for name in options.devices.split(","):
            extra, only = bench.SETS[name]
            views = OTHERS if "--demo-octo-replacement" in extra else VIEWS
            if options.views:
                views = {view: views[view] for view in options.views.split(",") if view in views}
            with bench.Demo(options.program, options.language, extra) as demo:
                live = serve.Live(demo, only=only)
                if not extra:
                    bench.furnish(chrome, live)
                results += pool.map(lambda job: take(chrome, live, folder, *job, views, name), jobs)
                live.close()
    problems = [problem for found in results for problem in found]
    print(folder, *problems, sep="\n")
    sys.exit(bool(problems))


if __name__ == "__main__":
    main()
