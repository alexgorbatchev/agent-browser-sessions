"""Exercise the service as separate HTTP clients, including a server restart."""
import base64
import json
import os
import secrets
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

ADMIN, READER, EDITOR, PROVISIONER = [secrets.token_hex(24) for _ in range(4)]
GATEWAY_KEY = secrets.token_hex(24)
ORIGIN = "https://sessions.example.org"
PROFILE = {"id": "orders", "label": "Orders", "url": "https://example.org/", "ready_selector": "main"}
NEW_PROFILE = {"id": "new-profile", "label": "New profile", "url": "https://example.org/"}
BINARY = sys.argv[1]


@contextmanager
def viewer_socket(addr, path, cookie_name, ticket):
    host, port = addr.split(":")
    nonce = base64.b64encode(secrets.token_bytes(16)).decode()
    with socket.create_connection((host, int(port)), timeout=5) as conn, conn.makefile("rb") as stream:
        conn.sendall((
            f"GET {path} HTTP/1.1\r\nHost: {addr}\r\n"
            "Connection: Upgrade\r\nUpgrade: websocket\r\n"
            f"Sec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Version: 13\r\n"
            f"Cookie: {cookie_name}={ticket}\r\n\r\n"
        ).encode())
        assert stream.readline().startswith(b"HTTP/1.1 101")
        while (line := stream.readline()) and line != b"\r\n":
            pass
        assert line == b"\r\n"
        assert stream.read(7) == b"\x82\x05frame"
        conn.sendall(b"\x82\x82mask\x02\x0a")
        assert stream.read(4) == b"\x82\x02ok"
        yield stream


def ws_send_text(conn, text):
    payload = text.encode()
    mask = secrets.token_bytes(4)
    header = bytearray([0x81])
    length = len(payload)
    if length < 126:
        header.append(0x80 | length)
    else:
        header.append(0x80 | 126)
        header.extend(length.to_bytes(2, "big"))
    header.extend(mask)
    masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
    conn.sendall(bytes(header) + masked)


def ws_recv(stream):
    head = stream.read(2)
    if len(head) < 2:
        return None, b""
    opcode = head[0] & 0x0f
    length = head[1] & 0x7f
    if length == 126:
        length = int.from_bytes(stream.read(2), "big")
    elif length == 127:
        length = int.from_bytes(stream.read(8), "big")
    data = stream.read(length)
    return opcode, data


@contextmanager
def mobile_socket(addr, lease):
    host, port = addr.split(":")
    nonce = base64.b64encode(secrets.token_bytes(16)).decode()
    with socket.create_connection((host, int(port)), timeout=5) as conn, conn.makefile("rb") as stream:
        conn.sendall((
            f"GET /desktop/orders/mobile HTTP/1.1\r\nHost: {addr}\r\n"
            "Connection: Upgrade\r\nUpgrade: websocket\r\n"
            f"Sec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Version: 13\r\n"
            f"Cookie: sessions_desktop={lease}\r\n\r\n"
        ).encode())
        assert stream.readline().startswith(b"HTTP/1.1 101")
        while (line := stream.readline()) and line != b"\r\n":
            pass
        assert line == b"\r\n"
        yield conn, stream


def desktop_socket(addr, lease):
    return viewer_socket(addr, "/desktop/orders/api/websockets", "sessions_desktop", lease)


def watch_socket(addr, ticket):
    return viewer_socket(addr, "/watch/orders/api/websockets", "sessions_watch", ticket)


class Notice(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        event = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert self.headers["Idempotency-Key"] == event["event_id"]
        self.server.events.append(event)
        self.send_response(200)
        self.end_headers()


def free_address():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return "127.0.0.1:" + str(sock.getsockname()[1])


def eventually(check, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            value = check()
            if value:
                return value
        except (ConnectionError, urllib.error.URLError):
            pass
        time.sleep(0.05)
    raise AssertionError("timed out waiting for " + str(check))


@contextmanager
def running(env):
    proc = subprocess.Popen([BINARY], env=env)
    try:
        eventually(lambda: urllib.request.urlopen("http://" + env["SESSIONS_BIND"] + "/health", timeout=1).status == 200)
        yield
    finally:
        proc.send_signal(signal.SIGTERM)
        try:
            assert proc.wait(timeout=60) == 0
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()


def run(tmp):
    chromium = tmp / "chromium"
    shutil.copyfile(Path(__file__).with_name("chromium.py"), chromium)
    chromium.chmod(0o700)
    viewer = tmp / "selkies"
    shutil.copyfile(Path(__file__).with_name("selkies.py"), viewer)
    viewer.chmod(0o700)
    grants = tmp / "grants.json"
    grants.write_text(json.dumps([
        {"name": "reporter", "token": READER, "sessions": ["orders"]},
        {"name": "provisioner", "token": PROVISIONER, "sessions": [], "allow_provision": True},
    ]))
    extra_grants = json.dumps([
        {"name": "editor", "token": EDITOR, "sessions": ["orders", "healthy"],
         "allow_input": True, "allow_eval": True, "allow_provision": True, "manage_existing": True},
    ])
    hook = HTTPServer(("127.0.0.1", 0), Notice)
    hook.events = []
    threading.Thread(target=hook.serve_forever, daemon=True).start()
    env = {**os.environ, "SESSIONS_BIND": free_address(), "SESSIONS_CHROMIUM": str(chromium),
           "SESSIONS_SELKIES": str(viewer),
           "SESSIONS_SIGN_IN_BASE": ORIGIN, "SESSIONS_GATEWAY_KEY": GATEWAY_KEY,
           "SESSIONS_GATEWAY_USER": "owner", "SESSIONS_WEB_DIR": str(Path(__file__).resolve().parents[4] / "web"),
           "SESSIONS_DATA_DIR": str(tmp / "data"), "SESSIONS_AGENTS_FILE": str(grants),
           "SESSIONS_AGENTS_JSON": extra_grants,
           "SESSIONS_ADMIN_TOKEN": ADMIN, "SESSIONS_NOTIFICATION_WEBHOOK": f"http://127.0.0.1:{hook.server_port}/notify"}

    def request(path, body=None, token=ADMIN, lease=None, status=200, desktop_cookie=None, watch_cookie=None, extra=None, capture_headers=None, method=None):
        url = "http://" + env["SESSIONS_BIND"] + path
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = "Bearer " + token
        if lease:
            headers["X-Session-Lease"] = lease
        if desktop_cookie:
            headers["Cookie"] = "sessions_desktop=" + desktop_cookie
        elif watch_cookie:
            headers["Cookie"] = "sessions_watch=" + watch_cookie
        if extra:
            headers.update(extra)
        req = urllib.request.Request(url, json.dumps(body).encode() if body is not None else None, headers, method=method)
        try:
            resp = urllib.request.urlopen(req, timeout=20)
        except urllib.error.HTTPError as exc:
            resp = exc
        with resp:
            data = resp.read()
            assert resp.status == status, (path, status, resp.status, data[:512])
            assert resp.headers["Cache-Control"] == "no-store"
            if path.startswith(("/desktop/", "/watch/")) and not path.endswith("/ticket"):
                assert "Set-Cookie" not in resp.headers
            if capture_headers is not None:
                capture_headers.update(resp.headers.items())
            if resp.headers.get_content_type() == "application/json":
                return json.loads(data)
            if resp.headers.get_content_type() == "image/png":
                assert int(resp.headers["X-Frame-Captured-At"]) <= time.time()
                assert data.startswith(b"\x89PNG")
            return data

    def cookie_ticket(headers, name):
        header = next((v for k, v in headers.items() if k.lower() == "set-cookie"), "")
        prefix = name + "="
        assert header.startswith(prefix), (header, headers)
        return header[len(prefix):].split(";", 1)[0]

    def session(path, *args, **kwargs):
        return request("/api/sessions/orders" + path, *args, **kwargs)

    with running(env):
        duplicate = subprocess.run([BINARY], env=env, capture_output=True, timeout=5)
        assert duplicate.returncode and b"another service instance" in duplicate.stderr
        request("/api/sessions", token=None, status=401)
        request("/api/whoami", token="bad", status=401)
        assert request("/api/whoami", token=READER) == {
            "name": "reporter", "role": "agent", "allow_input": False, "allow_visual_input": False, "allow_eval": False,
        }
        assert request("/api/whoami", token=EDITOR)["allow_input"]
        assert request("/api/whoami", token=EDITOR)["allow_eval"]
        request("/api/sessions", PROFILE, READER, status=403)
        request("/api/sessions", {**PROFILE, "url": "https://127.0.0.1"}, status=400)
        request("/api/sessions", {**PROFILE, "url": "https://example.org", "refresh_seconds": 1}, status=400)
        profiles = tmp / "data" / "sessions"
        profiles.rename(profiles.with_suffix(".backup"))
        try:
            request("/api/sessions", PROFILE, status=500)
        finally:
            profiles.with_suffix(".backup").rename(profiles)
        assert request("/api/sessions", PROFILE, status=201)["programmatic"] is True
        request("/api/sessions", PROFILE, status=409)
        request("/api/sessions", {**PROFILE, "id": "second"}, status=201)
        request("/api/provision", NEW_PROFILE, READER, status=403)
        request("/api/provision", NEW_PROFILE, None, status=401)
        request("/api/provision", {**NEW_PROFILE, "url": "https://127.0.0.1"}, PROVISIONER, status=400)
        request("/api/provision", {**NEW_PROFILE, "ready_selector": "main"}, PROVISIONER, status=400)
        request("/api/provision", {**NEW_PROFILE, "id": "orders"}, PROVISIONER, status=409)
        provisioned = request("/api/provision", NEW_PROFILE, PROVISIONER, status=201)
        assert provisioned["status"] == "needs_sign_in" and provisioned["programmatic"] is True
        assert provisioned["sign_in_url"] == ORIGIN + "/sign-in/new-profile"
        assert request("/api/provision", NEW_PROFILE, PROVISIONER)["status"] == "needs_sign_in"
        request("/api/provision", {**NEW_PROFILE, "url": "https://other.example/"}, PROVISIONER, status=409)
        assert [s["id"] for s in request("/api/sessions", token=PROVISIONER)] == ["new-profile"]
        session("", token=PROVISIONER, status=404)
        request("/api/sessions/new-profile", token=READER, status=404)
        pending = request("/api/sessions/new-profile/acquire", {}, PROVISIONER)["lease_id"]
        request("/api/sessions/new-profile/release", {}, PROVISIONER, pending)
        request("/api/sessions/new-profile/takeover", {}, PROVISIONER, status=403)
        request("/api/sessions/new-profile/watch", token=PROVISIONER, status=423)
        for sid, suffix, selector in [("healthy", "", "main"), ("needs-login", "signed-out", "main"),
                                      ("changed", "", ".missing"), ("offline", "unreachable", "main")]:
            request("/api/sessions", {**PROFILE, "id": sid, "url": PROFILE["url"] + suffix,
                    "refresh_seconds": 30, "ready_selector": selector}, status=201)
        assert [s["id"] for s in request("/api/sessions", token=READER)] == ["orders"]
        request("/api/sessions/second", token=READER, status=404)
        session("/thumbnail", status=204)
        session("/watch", status=204)
        request("/watch/orders/ticket", {}, status=204)
        request("/watch/orders/", status=404)
        request("/api/sessions/offline/acquire", {}, status=502)
        session("/takeover", {}, READER, status=403)
        initial = {s["id"]: s for s in request("/api/sessions")}
        assert initial["orders"]["last_accessed"] is None
        assert initial["offline"]["last_accessed"] is None
        assert initial["orders"]["last_refreshed"] is None
        assert request("/api/sessions/orders/programmatic", {"enabled": False}, method="PUT")["programmatic"] is False
        assert request("/api/sessions/orders/programmatic", {"enabled": False}, method="PUT")["programmatic"] is False
        assert request("/api/sessions/orders/programmatic", {"enabled": True}, method="PUT")["programmatic"] is True
        assert request("/api/sessions/orders/programmatic", {"enabled": False}, method="PUT")["programmatic"] is False
        lease_receipt = session("/acquire", {}, READER)
        request("/api/sessions/orders/programmatic", {"enabled": True}, method="PUT", status=409)
        lease = lease_receipt["lease_id"]
        view_token = lease_receipt["view_token"]
        assert lease_receipt["frame_url"] == ORIGIN + "/api/sessions/orders/frame"
        assert request("/api/sessions/orders/frame", token=view_token).startswith(b"\x89PNG")
        request("/api/sessions/orders/frame", token=None, status=401)
        request("/api/sessions/orders/frame", token=ADMIN, status=401)
        request("/api/sessions/second/frame", token=view_token, status=401)
        click = {"kind": "click", "x": 20, "y": 20}
        session("/visual", click, READER, lease, status=403)
        session("/visual", {"kind": "screenshot"}, ADMIN, lease, status=409)
        session("/programmatic", {"kind": "snapshot"}, READER, lease, status=400)
        session("/visual", {"kind": "screenshot"}, PROVISIONER, lease, status=404)
        second_lease = request("/api/sessions/second/acquire", {})["lease_id"]
        request("/api/sessions/second/visual", {"kind": "click", "x": 1280, "y": 0}, lease=second_lease, status=400)
        request("/api/sessions/second/programmatic", {"kind": "click", "reference": "bad"}, lease=second_lease, status=400)
        request("/api/sessions/second/programmatic", {"kind": "hover", "reference": "bad"}, lease=second_lease, status=400)
        request("/api/sessions/second/programmatic", {"kind": "scroll_into_view", "reference": "bad"}, lease=second_lease, status=400)
        request("/api/sessions/second/programmatic", {"kind": "fill", "reference": "bad", "text": "x"}, lease=second_lease, status=400)
        request("/api/sessions/second/programmatic", {"kind": "scroll", "direction": "down", "amount": 0}, lease=second_lease, status=400)
        request("/api/sessions/second/programmatic", {"kind": "press", "key": "--bad"}, lease=second_lease, status=400)
        request("/api/sessions/second/abandon", {}, lease=second_lease, status=400)
        request("/api/sessions/second/release", {}, lease=second_lease)
        session("/visual", {"kind": "scroll", "x": 10, "y": 10, "direction": "down"}, READER, lease, status=403)
        session("/visual", {"kind": "key", "key": "enter"}, READER, lease, status=403)
        session("/visual", {"kind": "type", "text": "x"}, READER, lease, status=403)
        session("/acquire", {}, EDITOR, status=409)
        session("/acquire", {"force": True}, EDITOR, status=409)
        reclaimed = session("/acquire", {"force": True}, READER)
        assert reclaimed["lease_id"] != lease
        session("/renew", {}, READER, lease, status=409)
        request("/api/sessions/orders/frame", token=view_token, status=401)
        lease = reclaimed["lease_id"]
        view_token = reclaimed["view_token"]
        assert request("/api/sessions/orders/frame", token=view_token).startswith(b"\x89PNG")
        session("/renew", {}, EDITOR, lease, status=409)
        session("/renew", {}, READER, status=400)
        assert session("/renew", {}, READER, lease)["lease_id"] == lease
        assert session("/action", {"action": "read"}, READER, lease)["text"] == "Orders"
        for cmd in [{"action": "click", "selector": "button"},
                    {"action": "fill", "selector": "#memo", "text": "a"},
                    {"action": "scroll", "x": 0, "y": 100},
                    {"action": "eval", "script": "return 1"}]:
            session("/action", cmd, READER, lease, status=403)
        session("/action", {"action": "navigate", "url": "https://other.example/"}, READER, lease, status=400)
        session("/action", {"action": "navigate", "url": "https://example.org/orders", "wait_selector": "main", "timeout_ms": 500}, READER, lease)
        session("/action", {"action": "wait", "timeout_ms": 50}, READER, lease)
        assert session("/action", {"action": "wait", "selector": "main", "text": "Orders", "timeout_ms": 500}, READER, lease)["ok"] is True
        session("/action", {"action": "wait", "selector": ".never", "timeout_ms": 200}, READER, lease, status=408)
        session("/action", {"action": "pointer", "x": 8, "y": 8}, READER, lease, status=400)
        assert session("/thumbnail", token=READER) == session("/thumbnail", token=READER)
        session("/watch", token=READER)
        watch_headers = {}
        watch_info = request("/watch/orders/ticket", {}, token=READER, capture_headers=watch_headers)
        assert watch_info["url"] == "/watch/orders/"
        watch_ticket = cookie_ticket(watch_headers, "sessions_watch")
        assert request("/watch/orders/", watch_cookie=watch_ticket) == b"Watch viewer"
        renewed_headers = {}
        request("/watch/orders/ticket", {}, token=READER, watch_cookie=watch_ticket, capture_headers=renewed_headers)
        assert cookie_ticket(renewed_headers, "sessions_watch") == watch_ticket
        request("/watch/orders/ticket", {}, token=None, watch_cookie=watch_ticket, status=401)
        request("/watch/orders/api/tokens", watch_cookie=watch_ticket, status=404)
        request("/watch/healthy/", watch_cookie=watch_ticket, status=404)
        with watch_socket(env["SESSIONS_BIND"], watch_ticket):
            pass
        session("/release", {}, READER, lease)
        request("/api/sessions/orders/frame", token=view_token, status=401)
        session("/renew", {}, READER, lease, status=409)
        lease = session("/acquire", {}, EDITOR)["lease_id"]
        session("/visual", click, EDITOR, lease, status=403)
        session("/action", {"action": "click", "selector": "a"}, EDITOR, lease)
        assert "clickable" in session("/action", {"action": "click", "selector": ".blocked", "timeout_ms": 200}, EDITOR, lease, status=400)["error"]
        session("/action", {"action": "fill", "selector": "#memo", "text": "notes"}, EDITOR, lease)
        assert "editable" in session("/action", {"action": "fill", "selector": "#file", "text": "notes", "timeout_ms": 200}, EDITOR, lease, status=400)["error"]
        assert "not found" in session("/action", {"action": "fill", "selector": ".missing", "text": "notes", "timeout_ms": 200}, EDITOR, lease, status=400)["error"]
        session("/action", {"action": "scroll", "x": 0, "y": 400}, EDITOR, lease)
        session("/action", {"action": "scroll", "x": 0, "y": 400, "selector": ".list"}, EDITOR, lease)
        assert "not found" in session("/action", {"action": "scroll", "x": 0, "y": 400, "selector": ".missing"}, EDITOR, lease, status=400)["error"]
        assert session("/action", {"action": "eval", "script": "return {count: 2}"}, EDITOR, lease)["value"] == {"count": 2}
        assert "boom" in session("/action", {"action": "eval", "script": "throw new ReferenceError('boom')"}, EDITOR, lease, status=400)["error"]
        assert "JSON-serializable" in session("/action", {"action": "eval", "script": "return circular"}, EDITOR, lease, status=400)["error"]
        assert session("")["lease_expires_at"] > 0
        watch_headers = {}
        request("/watch/orders/ticket", {}, token=READER, capture_headers=watch_headers)
        watch_ticket = cookie_ticket(watch_headers, "sessions_watch")
        with watch_socket(env["SESSIONS_BIND"], watch_ticket) as watch_ws:
            human = session("/takeover", {})["lease_id"]
            assert watch_ws.read(1) == b""
        request("/watch/orders/", watch_cookie=watch_ticket, status=404)
        request("/watch/orders/ticket", {}, token=READER, status=423)
        request("/watch/orders/ticket", {}, token=ADMIN, status=423)
        renew_headers = {}
        assert session("/renew", {}, lease=human, capture_headers=renew_headers)["lease_id"] == human
        assert cookie_ticket(renew_headers, "sessions_desktop") == human
        session("/takeover", {}, status=409)
        session("/acquire", {"force": True}, EDITOR, status=409)
        session("/acquire", {"force": True}, ADMIN, status=409)
        session("/action", {"action": "read"}, EDITOR, lease, status=409)
        session("/visual", click, EDITOR, lease, status=409)
        session("/programmatic", {"kind": "snapshot"}, EDITOR, lease, status=409)
        assert session("")["status"] == "private"
        session("/visual", {"kind": "screenshot"}, ADMIN, human, status=423)
        session("/programmatic", {"kind": "snapshot"}, ADMIN, human, status=423)
        request("/desktop/orders/", status=404)
        request("/desktop/orders/", token=EDITOR, desktop_cookie=lease, status=404)
        request("/desktop/healthy/", desktop_cookie=human, status=404)
        request("/desktop/orders/api/tokens", desktop_cookie=human, status=404)
        request("/desktop/orders/mobile", status=404)
        request("/desktop/orders/mobile", desktop_cookie=human, status=404)
        with mobile_socket(env["SESSIONS_BIND"], human) as (mconn, mstream):
            op, data = ws_recv(mstream)
            assert op == 1 and json.loads(data)["type"] == "meta"
            ws_send_text(mconn, json.dumps({"type": "resize", "width": 412, "height": 740, "dpr": 2}))
            got_frame = False
            got_meta = False
            for _ in range(4):
                op, data = ws_recv(mstream)
                if op == 2:
                    assert data == b"\xff\xd8\xff\xd9"
                    got_frame = True
                elif op == 1 and json.loads(data)["type"] == "meta":
                    assert json.loads(data)["width"] == 412
                    got_meta = True
                if got_frame and got_meta:
                    break
            assert got_frame and got_meta
            ws_send_text(mconn, json.dumps({"type": "tap", "x": 100, "y": 150}))
            op, data = ws_recv(mstream)
            assert op == 1 and json.loads(data)["type"] == "focus" and json.loads(data)["kind"] == "input"
            ws_send_text(mconn, json.dumps({"type": "scroll", "x": 100, "y": 150, "dx": 0, "dy": 120}))
            ws_send_text(mconn, json.dumps({"type": "text", "text": "hello"}))
            ws_send_text(mconn, json.dumps({"type": "key", "key": "Tab", "shift": False}))
            op, data = ws_recv(mstream)
            assert op == 1 and json.loads(data)["type"] == "focus"
            ws_send_text(mconn, json.dumps({"type": "select", "indices": [0]}))
            ws_send_text(mconn, json.dumps({"type": "nav", "action": "reload"}))
            op, data = ws_recv(mstream)
            assert op == 1 and json.loads(data)["type"] == "meta"
            ws_send_text(mconn, json.dumps({"type": "text", "text": "__open_popup__"}))
            popup_seen = False
            for _ in range(5):
                op, data = ws_recv(mstream)
                if op == 1:
                    msg = json.loads(data)
                    if msg["type"] == "meta" and len(msg["tabs"]) == 2:
                        assert any(t["id"] == "popup-1" and t["active"] for t in msg["tabs"])
                        popup_seen = True
                        break
            assert popup_seen
            ws_send_text(mconn, json.dumps({"type": "tab", "action": "switch", "id": "tab"}))
            ws_send_text(mconn, json.dumps({"type": "tab", "action": "close", "id": "popup-1"}))
            closed_seen = False
            for _ in range(6):
                op, data = ws_recv(mstream)
                if op == 1:
                    msg = json.loads(data)
                    if msg["type"] == "meta" and len(msg["tabs"]) == 1:
                        closed_seen = True
                        break
            assert closed_seen
            # Switching directly to the desktop viewer while mobile is active restores 1280x800.
            assert request("/desktop/orders/", desktop_cookie=human) == b"Private viewer"
        session("/watch", status=423)
        session("/thumbnail", lease=human, status=423)
        session("/watch", lease=human)
        for cmd in [{"action": "pointer", "x": 5, "y": 6}, {"action": "key", "key": "Enter"},
                    {"action": "scroll", "x": 0, "y": 320}, {"action": "text", "text": "hello"}]:
            session("/action", cmd, lease=human)
        session("/action", {"action": "key", "key": "unsupported"}, lease=human, status=502)
        assert request("/desktop/orders/", desktop_cookie=human) == b"Private viewer"
        with desktop_socket(env["SESSIONS_BIND"], human) as stream:
            assert session("/release", {}, lease=human)["status"] == "idle"
            assert stream.read(1) == b""
        request("/desktop/orders/", desktop_cookie=human, status=404)
        lease = session("/acquire", {}, READER)["lease_id"]
        session("/action", {"action": "challenge"}, READER, lease)
        relock = session("/acquire", {}, READER)["lease_id"]
        session("/release", {}, READER, relock)
        for path in ("/thumbnail", "/watch"):
            session(path)
            session(path, token=READER, status=423)
            session(path, token=None, status=401)
        op_watch_headers = {}
        request("/watch/orders/ticket", {}, capture_headers=op_watch_headers)
        op_watch_ticket = cookie_ticket(op_watch_headers, "sessions_watch")
        assert request("/watch/orders/", watch_cookie=op_watch_ticket) == b"Watch viewer"
        assert session("")["status"] == "needs_sign_in"
        assert session("")["control_mode"] == "none"
        request("/watch/orders/ticket", {}, token=READER, status=423)
        eventually(lambda: {e["session_id"] for e in hook.events} == {"orders", "needs-login", "changed"})
        assert len(hook.events) == 3
        healthy = request("/api/sessions/healthy")
        assert healthy["last_synced"] and healthy["last_refreshed"]
        assert request("/api/sessions/changed")["status"] == "needs_sign_in"
        assert request("/api/sessions/offline")["last_synced"] is None
        assert session("")["last_synced"]
    with running(env):
        audit = "/api/audit"
        history = audit + "?category=sign_in"
        checks = {e["session_id"]: e for e in request(history)["events"] if e["source"] == "scheduler"}
        assert checks["healthy"]["outcome"] == "unverified_selector"
        assert checks["needs-login"]["detail"] == "Signed-in element was missing"
        assert checks["changed"]["outcome"] == "needs_sign_in"
        assert checks["offline"]["outcome"] == "failed"
        assert all(e["timestamp"] and e["status"] is None for e in checks.values())
        scoped_history = request(history, token=READER)["events"]
        assert all(e["session_id"] == "orders" for e in scoped_history)
        assert any(e["detail"] == "Request private sign-in" for e in scoped_history)
        assert any(e["summary"] == "Browser started" for e in scoped_history)
        assert request("/api/sessions/changed")["check_state"] == "active"
        request(audit, token=None, status=401)
        request(audit + "?category=invalid", status=400)
        request(audit + "?limit=201", status=400)
        request(audit + "?before=0", status=400)
        request(audit + "?session_id=bad%20id", status=400)
        request(audit + "?session_id=new-profile", token=READER, status=404)
        page = request(audit + "?session_id=orders&category=session&limit=2", token=READER)
        assert len(page["events"]) == 2 and page["next_before"] == page["events"][-1]["id"]
        older = request(audit + "?session_id=orders&category=session&before=" + str(page["next_before"]), token=READER)
        assert all(e["id"] < page["next_before"] for e in older["events"])
        events = page["events"] + older["events"]
        assert any(e["action"] == "create" and e["status"] == 201 and e["actor"] == "operator" for e in events)
        assert any(e["action"] == "set_programmatic" and e["detail"] == "Disabled programmatic access" for e in events)
        assert all(e["session_id"] == "orders" and e["category"] == "session" for e in events)
        scoped = request(audit + "?limit=200", token=READER)["events"]
        assert {e["session_id"] for e in scoped} == {None, "orders"}
        assert all(e["actor"] == "reporter" for e in scoped if e["session_id"] is None)
        assert any(e["action"] == "lease_frame" and e["actor"] == "reporter" and e["outcome"] == "succeeded" for e in scoped)
        assert any(e["action"] == "acquire" and e["outcome"] == "succeeded" for e in scoped)
        assert any(e["action"] == "browser_action" and e["detail"] == "Fill field" and e["outcome"] == "denied" for e in scoped)
        [listed] = request("/api/sessions", token=READER)
        assert listed["id"] == "orders"
        viewed_at = max(e["last_timestamp"] for e in scoped
                        if e["action"] == "lease_frame" and e["outcome"] == "succeeded")
        assert listed["last_accessed"] >= viewed_at
        serialized = json.dumps(request(audit + "?limit=200"))
        for secret in (ADMIN, READER, EDITOR, PROVISIONER, GATEWAY_KEY, PROFILE["url"], "test-lease", view_token):
            assert secret not in serialized
        assert any(e["actor"] is None and e["outcome"] == "denied" for e in json.loads(serialized)["events"])
        before_poll = sum(e["count"] for e in scoped if e["action"] == "read")
        session("", token=READER)
        request("/api/sessions/%6Frders", token=READER)
        access = request(audit + "?session_id=orders&category=session&limit=200", token=READER)["events"]
        assert sum(e["count"] for e in access if e["action"] == "read") == before_poll + 2
        # A scheduled check opens this browser every 30 seconds, so one can be in progress on a slow machine.
        eventually(lambda: request("/api/sessions/healthy")["browser_running"] is False, 60)
        persisted_headers = {}
        persisted_thumb = request("/api/sessions/healthy/thumbnail", capture_headers=persisted_headers)
        assert persisted_thumb.startswith(b"\x89PNG") and persisted_headers.get("x-frame-captured-at")
        assert request("/api/sessions/new-profile", token=PROVISIONER)["status"] == "needs_sign_in"
        setup_path = "/api/sessions/new-profile"
        handoff_path = "/sign-in" + setup_path
        trusted = {"X-Forwarded-User": "owner", "X-Sessions-Gateway": GATEWAY_KEY, "Origin": ORIGIN}
        for page_path in ("/", "/index.html", "/sign-in/new-profile"):
            request(page_path, status=401)
            request(page_path, token=None, extra={"X-Forwarded-User": "owner"}, status=401)
            request(page_path, token=None, extra={**trusted, "X-Forwarded-User": "other"}, status=401)
            assert b"Browser sessions" in request(page_path, token=None, extra=trusted)
        request("/api/sessions", token=None, extra=trusted, status=401)
        assert request("/sign-in/api/whoami", token=None, extra=trusted)["role"] == "operator"
        request("/sign-in/api/audit", token=ADMIN, status=401)
        gateway_audit = request("/sign-in/api/audit?category=access", token=None, extra=trusted)
        assert any(e["actor"] == "operator" and e["source"] == "gateway" and e["action"] == "authenticate"
                   for e in gateway_audit["events"])
        gateway_list = request("/sign-in/api/sessions", token=None, extra=trusted)
        assert any(item["id"] == "new-profile" for item in gateway_list)
        request("/sign-in/api/sessions", {"id": "gw-csrf", "label": "CSRF", "url": "https://example.org/"}, token=None, extra={**trusted, "Origin": "https://other.example"}, status=403)
        gw_created = request("/sign-in/api/sessions", {"id": "gw-created", "label": "Gateway Created", "url": "https://example.org/"}, token=None, extra=trusted, status=201)
        assert gw_created["id"] == "gw-created"
        gw_watch_headers = {}
        request("/sign-in/watch/orders/ticket", {}, token=None, extra=trusted, capture_headers=gw_watch_headers)
        assert cookie_ticket(gw_watch_headers, "sessions_watch")
        assert request("/sign-in/api/sessions/orders/thumbnail", token=None, extra=trusted)
        assert request(setup_path)["status"] == "needs_sign_in"
        # Even a provisioning grant cannot reactivate an operator's stopped profile.
        lifecycle = setup_path + "/lifecycle"
        request(lifecycle, {"action": "archive"}, PROVISIONER, status=403)
        request(lifecycle, {"action": "delete"}, status=422)
        request(lifecycle, {"action": "pause", "extra": True}, status=422)
        request("/sign-in" + lifecycle, {"action": "pause"}, token=None,
                extra={**trusted, "Origin": "https://other.example"}, status=403)
        paused = request("/sign-in" + lifecycle, {"action": "pause"}, token=None, extra=trusted)
        assert paused["status"] == "paused" and not paused["browser_running"]
        assert "sign_in_url" not in request(setup_path, token=PROVISIONER)
        request("/api/provision", NEW_PROFILE, PROVISIONER, status=423)
        request(handoff_path + "/takeover", {}, token=None, extra=trusted, status=423)
        request("/sign-in/watch/new-profile/ticket", {}, token=None, extra=trusted, status=423)
        assert request(lifecycle, {"action": "resume"})["status"] == "needs_sign_in"
        assert request(setup_path, token=PROVISIONER)["sign_in_url"]
        # A paused profile can be edited without running the newly configured check.
        parked = "/api/sessions/gw-created"
        request(parked + "/lifecycle", {"action": "pause"})
        configured = request(parked, {"label": "Scheduled", "url": gw_created["url"],
                                      "ready_selector": "main", "refresh_seconds": 30}, method="PUT")
        assert configured["check_state"] == "paused" and configured["last_checked"] is None
        request(parked, {}, method="PATCH", status=400)
        request(parked, {"archived": True}, method="PATCH", status=422)
        request(parked, {"url": "https://other.example/"}, method="PATCH", status=400)
        request(parked, {"label": "Incomplete"}, method="PUT", status=422)
        renamed = request("/sign-in" + parked, {"label": "Parked"}, token=None, extra=trusted, method="PATCH")
        assert renamed == {**configured, "label": "Parked"}
        moved = request(parked, {"check_url": "https://example.org/account"}, method="PATCH")
        assert moved["check_url"] == "https://example.org/account"
        assert request(parked, {"check_url": None}, method="PATCH") == renamed
        request(handoff_path + "/takeover", {}, token=None, extra={**trusted, "Origin": "https://other.example"}, status=403)
        setup_check = {"url": "https://example.org/account", "ready_selector": ".account-only"}
        request(setup_path + "/schedule", setup_check, PROVISIONER, status=400)
        human = request(handoff_path + "/takeover", {}, token=None, extra=trusted)["lease_id"]
        request(setup_path + "/schedule", setup_check, ADMIN, human, status=423)
        released = request(handoff_path + "/release", {}, None, human, extra=trusted)
        assert released["sign_in_state"] == "unverified"
        assert released["last_refreshed"] and released["last_synced"] is None
        assert released["check_state"] == "unconfigured"
        assert released["last_check_result"] == "handoff_unverified"
        setup_lease = request(setup_path + "/acquire", {}, PROVISIONER)["lease_id"]
        read = request(setup_path + "/action", {"action": "check_candidates"}, PROVISIONER, setup_lease)
        assert read["candidates"] == [{"selector": ".account-only", "label": "Account"}]
        request(setup_path + "/schedule", {**setup_check, "url": "https://other.example/"}, PROVISIONER, setup_lease, status=400)
        for marker in (".missing", "main"):
            request(setup_path + "/schedule", {**setup_check, "ready_selector": marker}, PROVISIONER, setup_lease, status=400)
        assert request(setup_path, token=PROVISIONER)["refresh_seconds"] == 0
        scheduled = request(setup_path + "/schedule", setup_check, PROVISIONER, setup_lease)
        assert scheduled["refresh_seconds"] == 900 and scheduled["check_url"] == setup_check["url"]
        assert scheduled["last_synced"] and scheduled["ready_selector"] == ".account-only"
        assert scheduled["last_refreshed"] == scheduled["last_synced"]
        assert scheduled["check_verified"] is True
        assert scheduled["sign_in_state"] == "verified"
        assert scheduled["check_state"] == "paused_for_control"
        assert scheduled["last_check_result"] == "verified"
        request(setup_path + "/release", {}, PROVISIONER, setup_lease)
        after_release = request("/api/provision", NEW_PROFILE, PROVISIONER)
        assert after_release["refresh_seconds"] == 900
        assert after_release["check_state"] == "active"
        assert after_release["sign_in_state"] == "verified"
        request(setup_path, {"label": "Other"}, PROVISIONER, method="PATCH", status=403)
        renamed = request(setup_path, {"label": "Verified account"}, method="PATCH")
        assert renamed["sign_in_state"] == "verified" and renamed["last_synced"] == scheduled["last_synced"]
        assert renamed["check_url"] == scheduled["check_url"] and renamed["refresh_seconds"] == 900
        # Page content never decides sign-in: a handoff without a selector trusts the operator.
        wall_path = "/api/sessions/login-wall"
        request("/api/provision", {**NEW_PROFILE, "id": "login-wall", "url": "https://example.org/signed-out"}, PROVISIONER, status=201)
        wall = request("/sign-in" + wall_path + "/takeover", {}, token=None, extra=trusted)["lease_id"]
        wall_released = request("/sign-in" + wall_path + "/release", {}, None, wall, extra=trusted)
        assert wall_released["status"] == "idle" and wall_released["last_check_result"] == "handoff_unverified"
        wall_lease = request(wall_path + "/acquire", {}, PROVISIONER)["lease_id"]
        assert request(wall_path + "/action", {"action": "read"}, PROVISIONER, wall_lease)["url"] == "https://example.org/signed-out"
        assert request(wall_path)["last_checked"] == wall_released["last_checked"]
        request(wall_path + "/release", {}, PROVISIONER, wall_lease)
        request(wall_path + "/programmatic", {"enabled": False}, method="PUT")
        wall_history = request(history + "&session_id=login-wall")["events"]
        assert any(e["summary"] == "Browser closed after programmatic access changed" for e in wall_history)
        assert any(e["detail"] == "Private handoff without a selector" for e in wall_history)
        # Agents settle a pending sign-in themselves by verifying the selector check.
        managed_path = "/api/sessions/agent-managed"
        request("/api/provision", {**NEW_PROFILE, "id": "agent-managed"}, PROVISIONER, status=201)
        managed_lease = request(managed_path + "/acquire", {}, PROVISIONER)["lease_id"]
        managed = request(managed_path + "/schedule", setup_check, PROVISIONER, managed_lease)
        assert managed["sign_in_state"] == "verified" and managed["last_check_result"] == "verified"
        request(managed_path + "/release", {}, PROVISIONER, managed_lease)
        assert request(managed_path, token=PROVISIONER)["status"] == "idle"
        # A previous match is still useful history, but cannot verify a reopened browser.
        change_managed = managed_path + "/lifecycle"
        archived = request(change_managed, {"action": "archive"})
        assert archived["sign_in_state"] == "unknown" and archived["check_state"] == "paused"
        restored = request(change_managed, {"action": "restore"})
        assert restored["last_synced"] == managed["last_synced"] and restored["last_check_result"] == "verified"
        assert restored["sign_in_state"] == "pending_verification"
        assert restored["check_state"] == "active" and not restored["browser_running"]
        eventually(lambda: request(managed_path)["sign_in_state"] == "verified")
        assert request(managed_path)["browser_running"]
        # Resuming access must not re-enable a deliberately disabled schedule.
        disabled = request(managed_path + "/schedule/disable", {})
        request(change_managed, {"action": "pause"})
        resumed = request(change_managed, {"action": "resume"})
        assert resumed["check_state"] == "paused" and resumed["refresh_seconds"] == 0
        assert resumed["sign_in_state"] == "pending_verification"
        request("/api/sessions/healthy/schedule/disable", {}, token=READER, status=404)
        request(setup_path + "/schedule/disable", {}, token=EDITOR, status=404)
        healthy_schedule = "/api/sessions/healthy/schedule/disable"
        assert request(healthy_schedule, {}, token=EDITOR)["refresh_seconds"] == 0
        assert request(healthy_schedule, {}, token=EDITOR)["ready_selector"] == "main"
        assert session("")["status"] == "needs_sign_in"
        session("/thumbnail")
        session("/watch")
        assert session("")["status"] == "needs_sign_in"
        human = session("/takeover", {})["lease_id"]
        assert session("/abandon", {}, lease=human)["status"] == "needs_sign_in"
        session("/release", {}, lease=human, status=409)
        human = session("/takeover", {})["lease_id"]
        session("/release", {}, lease=human)
        lease = session("/acquire", {}, READER)["lease_id"]
        session("/action", {"action": "navigate", "url": "https://example.org/signed-out"}, READER, lease)
        assert session("")["status"] == "active"
        session("/action", {"action": "challenge"}, READER, lease)
        assert session("")["status"] == "needs_sign_in"
        session("/thumbnail")
        session("/watch")
        session("/watch", token=EDITOR, status=423)
        stuck = request("/api/sessions/needs-login/takeover", {})["lease_id"]
        request("/api/sessions/needs-login/lifecycle", {"action": "archive"}, status=409)
        request("/api/sessions/needs-login/release", {}, lease=stuck, status=423)
        assert request("/api/sessions/needs-login")["status"] == "private"
        # Take private control of an already-verified profile and let the server restart mid-control.
        request(setup_path + "/takeover", {})
        assert request(setup_path)["status"] == "private"
        [orders] = request("/api/sessions", token=READER)
        previous_times = (orders["last_accessed"], orders["last_refreshed"])
    updated_grants = json.loads(grants.read_text())
    updated_grants[-1]["allow_provision"] = False
    grants.write_text(json.dumps(updated_grants))
    with running(env):
        request("/api/provision", NEW_PROFILE, PROVISIONER, status=403)
        request(setup_path, token=PROVISIONER, status=404)
        assert request("/api/sessions", token=PROVISIONER) == []
        [orders] = request("/api/sessions", token=READER)
        assert previous_times == (orders["last_accessed"], orders["last_refreshed"])
        request("/api/audit?session_id=new-profile", token=PROVISIONER, status=404)
        assert all(e["session_id"] is None for e in request("/api/audit", token=PROVISIONER)["events"])
        assert eventually(
            lambda: request(setup_path)["status"] == "idle"
            and request(setup_path)["sign_in_state"] == "verified"
            and request(setup_path)["check_state"] == "active"
            and request(setup_path)["last_synced"]
        )
        assert request("/api/sessions/needs-login")["status"] == "needs_sign_in"
        still_disabled = request(managed_path)
        assert still_disabled["last_checked"] == disabled["last_checked"] and not still_disabled["browser_running"]
        assert still_disabled["sign_in_state"] == "pending_verification"
        assert request(parked)["status"] == "paused" and request(parked)["last_checked"] is None
        assert request(parked + "/lifecycle", {"action": "archive"})["paused"]
        assert any(e["summary"] == "Check after private control" and e["outcome"] == "verified"
                   for e in request(history + "&session_id=new-profile")["events"])
        current = request(setup_path)
        settings = {key: current[key] for key in ("url", "check_url", "ready_selector")}
        settings.update(label="Renamed", refresh_seconds=0)
        request("/api/sessions/orders", settings, token=READER, method="PUT", status=403)
        request(setup_path, {**settings, "url": "https://other.example/", "check_url": None}, method="PUT", status=400)
        request(setup_path, {**settings, "refresh_seconds": 1}, method="PUT", status=400)
        edited = request("/sign-in" + setup_path, settings, token=None, extra=trusted, method="PUT")
        assert edited["label"] == "Renamed" and edited["check_state"] == "paused" and edited["check_verified"]
        blocked = profiles / "new-profile.tmp"
        blocked.mkdir()
        try:
            request(setup_path, {**settings, "ready_selector": ".changed"}, method="PUT", status=500)
            restored = request(setup_path)
            assert restored["check_verified"] and restored["ready_selector"] == settings["ready_selector"]
            assert restored["last_synced"] == edited["last_synced"]
        finally:
            blocked.rmdir()
        resumed = request(setup_path, {**settings, "refresh_seconds": 300}, method="PUT")
        assert resumed["check_state"] == "active" and resumed["check_verified"]
        controlled = request(setup_path + "/acquire", {})["lease_id"]
        request(lifecycle, {"action": "pause"}, status=409)
        request(setup_path, {"label": "Busy"}, method="PATCH", status=409)
        request(setup_path, settings, method="PUT", status=409)
        request(setup_path + "/release", {}, lease=controlled)
        edited = request(setup_path, {**settings, "ready_selector": "main"}, method="PUT")
        assert not edited["check_verified"] and edited["last_synced"] is None
        paused = request(setup_path, {**settings, "ready_selector": ""}, method="PUT")
        assert paused["last_checked"] is None
        agent = request(setup_path + "/acquire", {})["lease_id"]
        request(setup_path + "/action", {"action": "read"}, lease=agent)
        assert request(setup_path)["last_checked"] is None
        request(setup_path + "/release", {}, lease=agent)
        watched = {}
        request("/watch/new-profile/ticket", {}, capture_headers=watched)
        watch_key = cookie_ticket(watched, "sessions_watch")
        assert request("/watch/new-profile/", watch_cookie=watch_key) == b"Watch viewer"
        blocked.mkdir()
        try:
            request(lifecycle, {"action": "archive"}, status=500)
            assert request(setup_path)["browser_running"] and not request(setup_path)["archived"]
            assert request("/watch/new-profile/", watch_cookie=watch_key) == b"Watch viewer"
        finally:
            blocked.rmdir()
        archived = request(lifecycle, {"action": "archive"})
        assert archived["status"] == "archived" and not archived["browser_running"]
        assert request(lifecycle, {"action": "archive"}) == archived
        request("/watch/new-profile/", watch_cookie=watch_key, status=404)
        request(lifecycle, {"action": "resume"}, status=423)
        request(setup_path, settings, method="PUT", status=423)
        request(setup_path, {"label": "Archived"}, method="PATCH", status=423)
        request(setup_path + "/acquire", {"force": True}, status=423)
        request(setup_path + "/thumbnail", status=423)
        request(setup_path + "/watch", status=423)
        request(setup_path + "/schedule/disable", {}, status=423)
        session("/lifecycle", {"action": "pause"}, EDITOR, status=403)
        assert session("/lifecycle", {"action": "pause"})["status"] == "paused"
        session("/acquire", {}, READER, status=423)
        assert session("", token=READER)["status"] == "paused"
    with running(env):
        assert request(setup_path)["status"] == "archived" and request(parked)["status"] == "archived"
        assert request(setup_path)["label"] == "Renamed" and request(setup_path)["sign_in_state"] == "unknown"
        assert request(lifecycle, {"action": "restore"})["status"] == "idle"
        assert session("/lifecycle", {"action": "resume"})["status"] == "needs_sign_in"
        acquired = session("/acquire", {}, READER)["lease_id"]
        session("/release", {}, READER, acquired)
        changes = request(history + "&session_id=new-profile&limit=200")["events"]
        assert any(e["detail"] == "Pause session" and e["source"] == "gateway" and e["outcome"] == "succeeded" for e in changes)
        assert any(e["summary"] == "Browser closed when session was archived" for e in changes)
        assert any(e["detail"] == "Restore session" and e["actor"] == "operator" for e in changes)
        redirect = {**settings, "check_url": "https://example.org/redirect-away", "refresh_seconds": 300}
        request(setup_path, redirect, method="PUT")
        eventually(lambda: request(setup_path)["status"] == "needs_sign_in")
        latest = request(history + "&session_id=new-profile")["events"][0]
        assert latest["detail"] == "Check page ended on a different origin"
        assert "redirect-away" not in json.dumps(latest) and "other.example" not in json.dumps(latest)
        restored = request(parked + "/lifecycle", {"action": "restore"})
        assert restored["status"] == "paused" and restored["last_checked"] is None
        assert restored["refresh_seconds"] == 30 and not restored["browser_running"]
        assert request(parked + "/lifecycle", {"action": "resume"})["check_state"] == "active"
        eventually(lambda: request(parked)["last_checked"] is not None)
    hook.shutdown()
    hook.server_close()


with tempfile.TemporaryDirectory() as directory:
    run(Path(directory))
