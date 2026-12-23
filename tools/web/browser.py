import base64
import json
import os
import shutil
import subprocess
import tempfile
import threading
import time
from pathlib import Path
from queue import Empty, Queue

PROGRAMS = ("chromium", "chromium-browser", "google-chrome", "google-chrome-stable")
FLATPAKS = ("/var/lib/flatpak", str(Path.home() / ".local/share/flatpak"))
SIZES = {
    "phone": (390, 844, 3, True),
    "bars": (390, 664, 3, True),
    "small": (360, 640, 3, True),
    "side": (844, 390, 3, True),
    "tablet": (820, 1180, 2, True),
    "laptop": (1440, 900, 1, False),
    "desk": (1920, 1080, 1, False),
}


def program(given=None):
    if given:
        return given
    for name in PROGRAMS:
        if found := shutil.which(name):
            return found
    for root in FLATPAKS:
        found = Path(root) / "app/com.google.Chrome/current/active/files/extra/chrome"
        if found.is_file():
            return str(found)
    raise SystemExit("give a Chrome or Chromium with --chrome")


class Browser:
    def __init__(self, given=None):
        self.folder = tempfile.mkdtemp(prefix="coldplate-chrome-")
        read_in, self.write = os.pipe()
        self.read, write_out = os.pipe()
        command = [program(given), "--headless=new", "--remote-debugging-pipe", "--no-first-run", "--disable-gpu",
                   "--no-default-browser-check", "--disable-extensions", "--disable-background-networking",
                   "--disable-component-update", "--disable-sync", "--hide-scrollbars", "--mute-audio",
                   f"--user-data-dir={self.folder}", "about:blank"]
        shell = ["sh", "-c", f'exec "$@" 3<&{read_in} 4>&{write_out}', "sh", *command]
        self.process = subprocess.Popen(shell, pass_fds=(read_in, write_out), stdout=subprocess.DEVNULL,
                                        stderr=subprocess.DEVNULL, start_new_session=True)
        os.close(read_in)
        os.close(write_out)
        self.number = 0
        self.lock = threading.Lock()
        self.answers = {}
        self.events = {}
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        kept = b""
        while True:
            try:
                part = os.read(self.read, 1 << 20)
            except OSError:
                return
            if not part:
                return
            kept += part
            *whole, kept = kept.split(b"\0")
            for text in whole:
                message = json.loads(text)
                if "id" in message:
                    self.answers.pop(message["id"]).put(message)
                elif queue := self.events.get(message.get("sessionId")):
                    queue(message)

    def call(self, method, params=None, session=None, timeout=30):
        with self.lock:
            self.number += 1
            message = {"id": self.number, "method": method, "params": params or {}}
            if session:
                message["sessionId"] = session
            answer = self.answers[self.number] = Queue()
            os.write(self.write, json.dumps(message).encode() + b"\0")
        try:
            result = answer.get(timeout=timeout)
        except Empty:
            raise TimeoutError(method) from None
        if "error" in result:
            raise RuntimeError(f"{method}: {result['error']['message']}")
        return result["result"]

    def page(self, size="phone", theme="dark", still=False):
        return Page(self, size, theme, still)

    def close(self):
        try:
            self.call("Browser.close", timeout=5)
        except (TimeoutError, RuntimeError, OSError):
            self.process.terminate()
        self.process.wait(10)
        shutil.rmtree(self.folder, ignore_errors=True)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


class Page:
    def __init__(self, browser, size, theme, still):
        self.browser = browser
        context = browser.call("Target.createBrowserContext")["browserContextId"]
        self.context = context
        target = browser.call("Target.createTarget", {"url": "about:blank", "browserContextId": context})["targetId"]
        self.session = browser.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
        self.problems = []
        self.requests = {}
        browser.events[self.session] = self.event
        self.width, self.height, self.scale, self.touch = SIZES[size] if isinstance(size, str) else size
        for domain in ("Page", "Runtime", "Network", "Log"):
            self.call(f"{domain}.enable")
        self.resize(self.width, self.height, self.scale, self.touch)
        self.call("Emulation.setEmulatedMedia", {"features": [
            {"name": "prefers-color-scheme", "value": theme},
            {"name": "prefers-reduced-motion", "value": "reduce" if still else "no-preference"}]})

    def resize(self, width, height, scale, touch):
        self.call("Emulation.setDeviceMetricsOverride",
                  {"width": width, "height": height, "deviceScaleFactor": scale, "mobile": touch})
        self.call("Emulation.setTouchEmulationEnabled", {"enabled": touch, "maxTouchPoints": 5 if touch else 1})

    def event(self, message):
        name, params = message["method"], message["params"]
        if name == "Runtime.exceptionThrown":
            details = params["exceptionDetails"]
            self.problems.append(details.get("exception", {}).get("description") or details["text"])
        elif name == "Runtime.consoleAPICalled" and params["type"] in ("error", "warning"):
            self.problems.append(" ".join(str(part.get("value", part.get("description"))) for part in params["args"]))
        elif name == "Log.entryAdded" and params["entry"]["level"] == "error":
            self.problems.append(f"{params['entry']['text']} {params['entry'].get('url', '')}")
        elif name == "Network.requestWillBeSent":
            self.requests[params["requestId"]] = {"url": params["request"]["url"], "at": params["timestamp"], "bytes": 0}
        elif name == "Network.loadingFinished" and params["requestId"] in self.requests:
            self.requests[params["requestId"]].update(bytes=params["encodedDataLength"], end=params["timestamp"])

    def call(self, method, params=None, timeout=30):
        return self.browser.call(method, params, self.session, timeout)

    def js(self, code, wait=False):
        result = self.call("Runtime.evaluate", {"expression": code, "returnByValue": True, "awaitPromise": wait,
                                                "userGesture": True}, 60)
        if "exceptionDetails" in result:
            details = result["exceptionDetails"]
            raise RuntimeError(details.get("exception", {}).get("description") or details["text"])
        return result["result"].get("value")

    def open(self, url):
        self.requests.clear()
        self.call("Page.navigate", {"url": url})

    def until(self, code, timeout=20):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            try:
                if value := self.js(code):
                    return value
            except RuntimeError:
                pass
            time.sleep(0.03)
        raise TimeoutError(code)

    def slow(self, latency=0, cpu=1, down=-1):
        self.call("Network.emulateNetworkConditions",
                  {"offline": False, "latency": latency, "downloadThroughput": down, "uploadThroughput": down})
        self.call("Emulation.setCPUThrottlingRate", {"rate": cpu})

    def box(self, selector):
        found = self.js(f"""(async () => {{ const e = document.querySelector({json.dumps(selector)});
            if (!e) return null; const was = e.getBoundingClientRect().y; e.scrollIntoView({{block: "center", behavior: "instant"}});
            if (e.getBoundingClientRect().y !== was) await new Promise((done) => setTimeout(done, 250));
            const b = e.getBoundingClientRect(); return [b.x, b.y, b.width, b.height]; }})()""", wait=True)
        if not found:
            raise RuntimeError(f"nothing matches {selector}")
        return found

    def press(self, x, y):
        if self.touch:
            self.call("Input.dispatchTouchEvent", {"type": "touchStart", "touchPoints": [{"x": x, "y": y}]})
            self.call("Input.dispatchTouchEvent", {"type": "touchEnd", "touchPoints": []})
        else:
            for kind in ("mousePressed", "mouseReleased"):
                self.call("Input.dispatchMouseEvent",
                          {"type": kind, "x": x, "y": y, "button": "left", "buttons": 1, "clickCount": 1})

    def tap(self, selector):
        x, y, width, height = self.box(selector)
        self.press(x + width / 2, y + height / 2)

    def drag(self, start, end, steps=8, hold=None):
        def send(kind, x, y):
            if self.touch:
                points = [] if kind == "touchEnd" else [{"x": x, "y": y}]
                self.call("Input.dispatchTouchEvent", {"type": kind, "touchPoints": points})
            else:
                name = {"touchStart": "mousePressed", "touchMove": "mouseMoved", "touchEnd": "mouseReleased"}[kind]
                self.call("Input.dispatchMouseEvent", {"type": name, "x": x, "y": y, "button": "left", "buttons": 1, "clickCount": 1})

        send("touchStart", *start)
        for step in range(1, steps + 1):
            send("touchMove", start[0] + (end[0] - start[0]) * step / steps, start[1] + (end[1] - start[1]) * step / steps)
        if hold:
            hold()
        send("touchEnd", *end)
        time.sleep(0.35 if self.touch else 0)

    def key(self, key, code=None, text=""):
        for kind in ("keyDown", "keyUp"):
            self.call("Input.dispatchKeyEvent", {"type": kind, "key": key, "code": code or key, "text": text if kind == "keyDown" else "",
                                                 "windowsVirtualKeyCode": {"Enter": 13, "Escape": 27, "Tab": 9, "ArrowUp": 38, "ArrowDown": 40,
                                                                          "ArrowLeft": 37, "ArrowRight": 39, "PageDown": 34, "End": 35}.get(key, 0)})

    def shot(self, path, whole=False):
        params = {"format": "png", "captureBeyondViewport": whole}
        if whole:
            size = self.call("Page.getLayoutMetrics")["cssContentSize"]
            params["clip"] = {"x": 0, "y": 0, "width": size["width"], "height": size["height"], "scale": 1}
        Path(path).write_bytes(base64.b64decode(self.call("Page.captureScreenshot", params)["data"]))

    def close(self):
        self.browser.events.pop(self.session, None)
        self.browser.call("Target.disposeBrowserContext", {"browserContextId": self.context})
