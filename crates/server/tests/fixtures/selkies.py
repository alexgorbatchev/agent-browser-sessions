#!/usr/bin/env python3
"""Stand in for Selkies at the local HTTP and WebSocket proxy boundary."""

import base64
import hashlib
import os
from http.server import BaseHTTPRequestHandler
from socketserver import ThreadingUnixStreamServer


class Viewer(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        assert self.headers.get("Cookie") is None
        if os.environ.get("SELKIES_ENABLE_BASIC_AUTH") == "true":
            user = os.environ["SELKIES_BASIC_AUTH_USER"]
            view_pass = os.environ["SELKIES_BASIC_AUTH_VIEWONLY_PASSWORD"]
            expected = "Basic " + base64.b64encode(f"{user}:{view_pass}".encode()).decode()
            assert self.headers.get("Authorization") == expected
            assert os.environ["SELKIES_BASIC_AUTH_PASSWORD"] != view_pass
            body = b"Watch viewer"
        else:
            assert self.headers.get("Authorization") is None
            body = b"Private viewer"
        prefix = os.environ["SELKIES_SUBFOLDER"]
        if self.path == prefix + "/api/websockets":
            assert self.headers["Upgrade"].lower() == "websocket"
            key = self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
            accept = base64.b64encode(hashlib.sha1(key.encode()).digest()).decode()
            self.send_response(101)
            self.send_header("Connection", "Upgrade")
            self.send_header("Upgrade", "websocket")
            self.send_header("Sec-WebSocket-Accept", accept)
            self.end_headers()
            self.wfile.write(b"\x82\x05frame")
            assert self.rfile.read(8) == b"\x82\x82mask\x02\x0a"
            self.wfile.write(b"\x82\x02ok")
            self.rfile.read()
            self.close_connection = True
            return
        assert self.path == prefix + "/"
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Set-Cookie", "backend=never-forwarded")
        self.end_headers()
        self.wfile.write(body)


with ThreadingUnixStreamServer(os.environ["SELKIES_UNIX_SOCKET"], Viewer) as server:
    server.serve_forever()
