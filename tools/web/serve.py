import argparse
import json
import re
import shutil
import sys
import threading
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench

SOURCE = bench.ROOT / "crates/coldplate-engine/src/web"
LOCAL = {"/page.css": "text/css; charset=utf-8", "/page.js": "text/javascript; charset=utf-8"}
SECURITY = ("default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")


def icons():
    found = {}
    for line in (bench.ROOT / "crates/coldplate-ui/ui/icons.slint").read_text().splitlines():
        if match := re.match(r'\s*out property <string> ([\w-]+): "([^"]+)";', line):
            found[match[1]] = match[2]
    drawn = (bench.ROOT / "crates/coldplate-engine/src/icons.rs").read_text()
    for name, path in re.findall(r'\(\s*"([\w-]+)",\s*"(M [^"]+)",?\s*\)', drawn):
        found.setdefault(name, path)
    return found


class Relay(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def answer(self, kind, body):
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Security-Policy", SECURITY)
        self.end_headers()
        self.wfile.write(body)

    def page(self):
        link = HTTPConnection("127.0.0.1", self.server.demo.port)
        link.request("GET", "/")
        served = link.getresponse().read().decode()
        start = json.loads(re.search(r'type="application/json">(.*?)</script>', served, re.S)[1])
        start["icons"] = icons()
        text = (SOURCE / "page.html").read_text().replace("{version}", "live")
        return text.replace("{start}", json.dumps(start).replace("<", "\\u003c")).encode()

    def frames(self, answer):
        kept = b""
        while part := answer.read1(65536):
            *whole, kept = (kept + part).split(b"\n\n")
            for text in whole:
                if text.startswith(b"event: devices\n"):
                    told = json.loads(text.split(b"data: ", 1)[1])
                    told["devices"] = [one for one in told["devices"] if one["name"] in self.server.only]
                    told["unread"] = []
                    text = b"event: devices\ndata: " + json.dumps(told).encode()
                yield text + b"\n\n"

    def relay(self):
        path = self.path.split("?")[0]
        if self.command == "GET" and path == "/":
            return self.answer("text/html; charset=utf-8", self.page())
        if self.command == "GET" and path in LOCAL:
            return self.answer(LOCAL[path], (SOURCE / path[1:]).read_bytes())
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        link = HTTPConnection("127.0.0.1", self.server.demo.port)
        kept = {name: value for name, value in self.headers.items() if name in ("Authorization", "Content-Type")}
        try:
            link.request(self.command, self.path, body, kept)
            answer = link.getresponse()
        except OSError:
            self.close_connection = True
            return self.send_error(502)
        self.send_response(answer.status)
        for name, value in answer.getheaders():
            self.send_header(name.replace("\n", ""), value.replace("\n", ""))
        self.end_headers()
        self.close_connection |= "Content-Length" not in answer.headers
        whole = self.server.only is None or path != "/events" or answer.status != 200
        try:
            for part in iter(lambda: answer.read1(65536), b"") if whole else self.frames(answer):
                self.wfile.write(part)
                self.wfile.flush()
        except OSError:
            self.close_connection = True
        finally:
            link.close()

    do_GET = do_POST = relay

    def log_message(self, *_):
        return


class Server(ThreadingHTTPServer):
    request_queue_size = 64
    daemon_threads = True


class Live:
    def __init__(self, demo, port=0, only=None):
        self.server = Server(("127.0.0.1", port), Relay)
        self.server.only = only
        self.server.demo = demo
        self.port = self.server.server_port
        self.code = demo.code
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()


def main():
    parser = argparse.ArgumentParser(description="Serves the web page from the source files with a demo device behind it. "
                                                 "Reload the browser after an edit; nothing is compiled.")
    parser.add_argument("--program", help="the window's binary; the newest build if left out")
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--language", default="en")
    parser.add_argument("--devices", default="all", choices=bench.SETS, help="which simulated devices are connected")
    options = parser.parse_args()
    if not shutil.which("bwrap"):
        parser.error("needs bubblewrap")
    extra, only = bench.SETS[options.devices]
    with bench.Demo(options.program, options.language, extra) as demo:
        live = Live(demo, options.port, only)
        print(f"http://127.0.0.1:{live.port}/#{live.code}", flush=True)
        try:
            threading.Event().wait()
        except KeyboardInterrupt:
            live.close()


if __name__ == "__main__":
    main()
