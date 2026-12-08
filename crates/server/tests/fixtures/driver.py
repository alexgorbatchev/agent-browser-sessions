#!/usr/bin/env python3
"""A deterministic WebDriver protocol peer for the broker integration tests."""
import base64
import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

FRAME = base64.b64encode(b"\x89PNG\r\n\x1a\nfixture").decode()


class Driver(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, value, status=200):
        data = json.dumps({"value": value}).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/status":
            self.reply({"ready": True})
        elif self.path == "/session/mock/screenshot":
            self.reply(FRAME)
        else:
            self.send_error(404)

    def do_DELETE(self):
        self.reply(None)

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/session":
            args = request["capabilities"]["alwaysMatch"]["goog:chromeOptions"]["args"]
            assert "--remote-debugging-pipe" in args and "--no-sandbox" not in args
            assert any(arg.startswith("--proxy-server=http://127.0.0.1:") for arg in args)
            self.server.guest = any(arg.startswith("--user-data-dir=") and "/sessions-check-" in arg for arg in args)
            self.reply({"sessionId": "mock"})
            return
        command = self.path.removeprefix("/session/mock")
        if command == "/url":
            self.server.url = request["url"]
            self.reply(None)
        elif command == "/execute/sync":
            self.script(request)
        elif command == "/element":
            self.reply({"element-6066-11e4-a52e-4f735466cecf": "element"})
        elif command in ("/element/element/click", "/actions"):
            self.reply(None)
        elif command == "/goog/cdp/execute":
            self.reply({"data": FRAME} if request["cmd"] == "Page.captureScreenshot" else None)
        else:
            self.send_error(404)

    def script(self, request):
        script, args = request["script"], request["args"]
        url = self.server.url
        if "const challenge" in script:
            ready = args[0] != ".missing" and "/signed-out" not in url
            if args[0] == ".account-only":
                ready = not self.server.guest and url.endswith("/account")
            challenge = "/signed-out" in url
            if "document.body?.innerText" in script:
                self.reply({"page": {"text": "Orders", "url": url, "title": "Account"}, "ready": ready})
            elif "const controls" in script:
                self.reply(None if challenge or not url.startswith(args[1] + "/") else
                           {"url": url, "candidates": [{"selector": ".account-only", "label": "Account"}]})
            else:
                self.reply({"url": "chrome-error://chromewebdata" if "/unreachable" in url else url,
                            "ready": ready, "challenge": challenge})
        elif "scale:Math.min" in script:
            self.reply({"x": 0, "y": 0, "width": 1280, "height": 800, "scale": 0.25})
        elif "window.scrollBy" in script:
            self.reply(None)
        elif "HTMLInputElement" in script:
            self.reply(args[0] == "#memo")
        else:
            self.send_error(400)


port = int(next(arg[7:] for arg in sys.argv if arg.startswith("--port=")))
server = HTTPServer(("127.0.0.1", port), Driver)
server.url = "about:blank"
server.serve_forever()
