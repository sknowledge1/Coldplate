import argparse
import json
import socket
import statistics
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench
import browser

READY = """(() => { const e = document.querySelector("[data-live], .tile-value");
    return e && /\\d/.test(e.textContent) ? performance.now() : 0; })()"""


def exchange(port, request, turns=25):
    times = []
    with socket.create_connection(("127.0.0.1", port)) as link:
        for _ in range(turns):
            begun = time.perf_counter()
            link.sendall(request)
            kept = b""
            while b"\r\n\r\n" not in kept:
                kept += link.recv(65536)
            head, body = kept.split(b"\r\n\r\n", 1)
            length = int(next(line.split(b":")[1] for line in head.split(b"\r\n") if line.lower().startswith(b"content-length")))
            while len(body) < length:
                body += link.recv(65536)
            times.append((time.perf_counter() - begun) * 1000)
    return times


def load(chrome, demo, size, warm):
    page = chrome.page(size)
    page.slow(latency=20, cpu=4, down=5_000_000)
    url = f"http://127.0.0.1:{demo.port}/#{demo.password}"
    page.open(url)
    first = page.until(READY)
    result = {"cold ms": round(first), "requests": len(page.requests)}
    time.sleep(0.5)
    result["cold kB"] = round(sum(r["bytes"] for r in page.requests.values()) / 1000, 1)
    if warm:
        page.call("Page.navigate", {"url": "about:blank"})
        page.open(url)
        time.sleep(0.05)
        result["warm ms"] = round(page.until(READY))
    result["problems"] = page.problems
    page.close()
    return result


def processor(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) * 10


def stream(demo, seconds):
    with browser.Browser(demo.chrome) as chrome:
        page = chrome.page("phone")
        page.open(f"http://127.0.0.1:{demo.port}/#{demo.password}")
        page.until(READY)
        size = {"bytes": 0}
        kept = page.browser.events[page.session]

        def count(message):
            if message["method"] == "Network.dataReceived":
                size["bytes"] += message["params"]["dataLength"]
            kept(message)

        page.browser.events[page.session] = count
        page.call("Performance.enable")
        before = {m["name"]: m["value"] for m in page.call("Performance.getMetrics")["metrics"]}
        begun = processor(demo.pid())
        time.sleep(seconds)
        after = {m["name"]: m["value"] for m in page.call("Performance.getMetrics")["metrics"]}
        spent = processor(demo.pid()) - begun
        return {"bytes per second": round(size["bytes"] / seconds),
                "service cpu ms per second": round(spent / seconds, 1),
                "page cpu ms per second": round((after["TaskDuration"] - before["TaskDuration"]) * 1000 / seconds, 1),
                "nodes": round(after["Nodes"]), "heap MB": round(after["JSHeapUsedSize"] / 1e6, 1)}


def main():
    parser = argparse.ArgumentParser(description="Measures the web page against a demo device: loading, answers, "
                                                 "the live stream and what both ends spend on it.")
    parser.add_argument("--program", help="the window's binary; the newest build if left out")
    parser.add_argument("--chrome", help="a Chrome or Chromium")
    parser.add_argument("--seconds", type=int, default=10, help="how long to watch the live stream")
    parser.add_argument("--turns", type=int, default=5, help="how often to load the page")
    options = parser.parse_args()
    with bench.Demo(options.program) as demo, browser.Browser(options.chrome) as chrome:
        demo.chrome = options.chrome
        time.sleep(1)
        icon = exchange(demo.port, b"GET /icon.svg HTTP/1.1\r\nHost: x\r\n\r\n")
        begin = exchange(demo.port, b"POST /begin HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n")
        loads = [load(chrome, demo, "phone", True) for _ in range(options.turns)]
        idle = processor(demo.pid())
        time.sleep(4)
        idle = (processor(demo.pid()) - idle) / 4
        report = {
            "answer ms": {"a file": round(statistics.median(icon), 2), "a request": round(statistics.median(begin), 2)},
            "load": {key: statistics.median(turn[key] for turn in loads) for key in loads[0] if key != "problems"},
            "service cpu ms per second without a viewer": idle,
            "live": stream(demo, options.seconds),
            "problems": [problem for turn in loads for problem in turn["problems"]],
        }
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
