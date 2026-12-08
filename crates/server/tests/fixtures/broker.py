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
def desktop_socket(addr, lease):
    host, port = addr.split(":")
    nonce = base64.b64encode(secrets.token_bytes(16)).decode()
    with socket.create_connection((host, int(port)), timeout=5) as conn, conn.makefile("rb") as stream:
        conn.sendall((
            f"GET /desktop/orders/api/websockets HTTP/1.1\r\nHost: {addr}\r\n"
            "Connection: Upgrade\r\nUpgrade: websocket\r\n"
            f"Sec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Version: 13\r\n"
            f"Cookie: sessions_desktop={lease}\r\n\r\n"
        ).encode())
        assert stream.readline().startswith(b"HTTP/1.1 101")
        while (line := stream.readline()) and line != b"\r\n":
            pass
        assert line == b"\r\n"
        assert stream.read(7) == b"\x82\x05frame"
        conn.sendall(b"\x82\x82mask\x02\x0a")
        assert stream.read(4) == b"\x82\x02ok"
        yield stream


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
            assert proc.wait(timeout=10) == 0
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
         "allow_input": True, "allow_provision": True, "manage_existing": True},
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

    def request(path, body=None, token=ADMIN, lease=None, status=200, desktop_cookie=None, extra=None):
        url = "http://" + env["SESSIONS_BIND"] + path
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = "Bearer " + token
        if lease:
            headers["X-Session-Lease"] = lease
        if desktop_cookie:
            headers["Cookie"] = "sessions_desktop=" + desktop_cookie
        if extra:
            headers.update(extra)
        req = urllib.request.Request(url, json.dumps(body).encode() if body is not None else None, headers)
        try:
            resp = urllib.request.urlopen(req, timeout=10)
        except urllib.error.HTTPError as exc:
            resp = exc
        with resp:
            data = resp.read()
            assert resp.status == status, (path, status, resp.status, data[:512])
            assert resp.headers["Cache-Control"] == "no-store"
            if path.startswith("/desktop/"):
                assert "Set-Cookie" not in resp.headers
            if resp.headers.get_content_type() == "application/json":
                return json.loads(data)
            if resp.headers.get_content_type() == "image/png":
                assert int(resp.headers["X-Frame-Captured-At"]) <= time.time()
                assert data.startswith(b"\x89PNG")
            return data

    def session(path, *args, **kwargs):
        return request("/api/sessions/orders" + path, *args, **kwargs)

    with running(env):
        duplicate = subprocess.run([BINARY], env=env, capture_output=True, timeout=5)
        assert duplicate.returncode and b"another service instance" in duplicate.stderr
        request("/api/sessions", token=None, status=401)
        request("/api/whoami", token="bad", status=401)
        assert request("/api/whoami", token=READER) == {
            "name": "reporter", "role": "agent", "allow_input": False, "allow_visual_input": False,
        }
        assert request("/api/whoami", token=EDITOR)["allow_input"]
        request("/api/sessions", PROFILE, READER, status=403)
        request("/api/sessions", {**PROFILE, "url": "https://127.0.0.1"}, status=400)
        request("/api/sessions", {**PROFILE, "url": "https://example.org", "refresh_seconds": 1}, status=400)
        profiles = tmp / "data" / "sessions"
        profiles.rename(profiles.with_suffix(".backup"))
        try:
            request("/api/sessions", PROFILE, status=500)
        finally:
            profiles.with_suffix(".backup").rename(profiles)
        assert request("/api/sessions", PROFILE, status=201)["status"] == "idle"
        request("/api/sessions", PROFILE, status=409)
        request("/api/sessions", {**PROFILE, "id": "second"}, status=201)
        request("/api/provision", NEW_PROFILE, READER, status=403)
        request("/api/provision", NEW_PROFILE, None, status=401)
        request("/api/provision", {**NEW_PROFILE, "url": "https://127.0.0.1"}, PROVISIONER, status=400)
        request("/api/provision", {**NEW_PROFILE, "ready_selector": "main"}, PROVISIONER, status=400)
        request("/api/provision", {**NEW_PROFILE, "programmatic": True}, PROVISIONER, status=400)
        request("/api/provision", {**NEW_PROFILE, "id": "orders"}, PROVISIONER, status=409)
        provisioned = request("/api/provision", NEW_PROFILE, PROVISIONER, status=201)
        assert provisioned["status"] == "needs_sign_in"
        assert provisioned["sign_in_url"] == ORIGIN + "/sign-in/new-profile"
        assert request("/api/provision", NEW_PROFILE, PROVISIONER)["status"] == "needs_sign_in"
        request("/api/provision", {**NEW_PROFILE, "url": "https://other.example/"}, PROVISIONER, status=409)
        assert [s["id"] for s in request("/api/sessions", token=PROVISIONER)] == ["new-profile"]
        session("", token=PROVISIONER, status=404)
        request("/api/sessions/new-profile", token=READER, status=404)
        request("/api/sessions/new-profile/acquire", {}, PROVISIONER, status=423)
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
        request("/api/sessions/offline/acquire", {}, status=502)
        session("/takeover", {}, READER, status=403)
        lease = session("/acquire", {}, READER)["lease_id"]
        click = {"kind": "click", "x": 20, "y": 20}
        session("/visual", click, READER, lease, status=403)
        session("/programmatic", {"kind": "snapshot"}, READER, lease, status=400)
        session("/visual", {"kind": "screenshot"}, PROVISIONER, lease, status=404)
        session("/acquire", {}, EDITOR, status=409)
        session("/renew", {}, EDITOR, lease, status=409)
        session("/renew", {}, READER, status=400)
        assert session("/renew", {}, READER, lease)["lease_id"] == lease
        assert session("/action", {"action": "read"}, READER, lease)["text"] == "Orders"
        for cmd in [{"action": "click", "selector": "button"}, {"action": "fill", "selector": "#memo", "text": "a"}]:
            session("/action", cmd, READER, lease, status=403)
        session("/action", {"action": "navigate", "url": "https://other.example/"}, READER, lease, status=400)
        session("/action", {"action": "navigate", "url": "https://example.org/orders"}, READER, lease)
        session("/action", {"action": "pointer", "x": 8, "y": 8}, READER, lease, status=400)
        assert session("/thumbnail", token=READER) == session("/thumbnail", token=READER)
        session("/watch", token=READER)
        session("/release", {}, READER, lease)
        session("/renew", {}, READER, lease, status=409)
        lease = session("/acquire", {}, EDITOR)["lease_id"]
        session("/visual", click, EDITOR, lease, status=403)
        session("/action", {"action": "click", "selector": "a"}, EDITOR, lease)
        session("/action", {"action": "fill", "selector": "#memo", "text": "notes"}, EDITOR, lease)
        session("/action", {"action": "fill", "selector": "#file", "text": "notes"}, EDITOR, lease, status=502)
        human = session("/takeover", {})["lease_id"]
        session("/takeover", {}, status=409)
        session("/action", {"action": "read"}, EDITOR, lease, status=409)
        session("/visual", click, EDITOR, lease, status=409)
        session("/programmatic", {"kind": "snapshot"}, EDITOR, lease, status=409)
        assert session("")["status"] == "private"
        session("/visual", {"kind": "screenshot"}, ADMIN, human, status=423)
        request("/desktop/orders/", status=404)
        request("/desktop/orders/", token=EDITOR, desktop_cookie=lease, status=404)
        request("/desktop/healthy/", desktop_cookie=human, status=404)
        request("/desktop/orders/api/tokens", desktop_cookie=human, status=404)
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
        session("/acquire", {}, READER, status=423)
        for path in ("/thumbnail", "/watch"):
            session(path)
            session(path, token=READER, status=423)
            session(path, token=None, status=401)
        eventually(lambda: {e["session_id"] for e in hook.events} == {"orders", "needs-login"})
        assert len(hook.events) == 2
        assert request("/api/sessions/healthy")["last_synced"]
        assert request("/api/sessions/changed")["status"] == "error"
        assert request("/api/sessions/offline")["last_synced"] is None
        assert session("")["last_synced"]
    with running(env):
        assert request("/api/sessions/new-profile", token=PROVISIONER)["status"] == "needs_sign_in"
        setup_path = "/api/sessions/new-profile"
        handoff_path = "/sign-in" + setup_path
        trusted = {"X-Forwarded-User": "owner", "X-Sessions-Gateway": GATEWAY_KEY, "Origin": ORIGIN}
        request("/sign-in/new-profile", status=401)
        request("/sign-in/new-profile", token=None, extra={"X-Forwarded-User": "owner"}, status=401)
        request("/sign-in/new-profile", token=None, extra={**trusted, "X-Forwarded-User": "other"}, status=401)
        assert b"Browser sessions" in request("/sign-in/new-profile", token=None, extra=trusted)
        assert request(setup_path)["status"] == "needs_sign_in"
        request(handoff_path + "/takeover", {}, token=None, extra={**trusted, "Origin": "https://other.example"}, status=403)
        setup_check = {"url": "https://example.org/account", "ready_selector": ".account-only"}
        request(setup_path + "/schedule", setup_check, PROVISIONER, status=400)
        human = request(handoff_path + "/takeover", {}, token=None, extra=trusted)["lease_id"]
        request(setup_path + "/schedule", setup_check, ADMIN, human, status=423)
        request(handoff_path + "/release", {}, None, human, extra=trusted)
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
        request(setup_path + "/release", {}, PROVISIONER, setup_lease)
        assert request("/api/provision", NEW_PROFILE, PROVISIONER)["refresh_seconds"] == 900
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
        session("/action", {"action": "navigate", "url": "https://example.org/signed-out"}, READER, lease, status=423)
        assert session("")["status"] == "needs_sign_in"
        session("/thumbnail")
        session("/watch")
        session("/watch", token=EDITOR, status=423)
        stuck = request("/api/sessions/needs-login/takeover", {})["lease_id"]
        request("/api/sessions/needs-login/release", {}, lease=stuck, status=423)
        assert request("/api/sessions/needs-login")["status"] == "private"
    updated_grants = json.loads(grants.read_text())
    updated_grants[-1]["allow_provision"] = False
    grants.write_text(json.dumps(updated_grants))
    persisted = profiles / "new-profile.json"
    metadata = json.loads(persisted.read_text())
    metadata["record"].update(last_checked=0, last_synced=None)
    persisted.write_text(json.dumps(metadata))
    with running(env):
        request("/api/provision", NEW_PROFILE, PROVISIONER, status=403)
        request(setup_path, token=PROVISIONER, status=404)
        assert request("/api/sessions", token=PROVISIONER) == []
        assert eventually(lambda: request(setup_path)["last_synced"])
    hook.shutdown()
    hook.server_close()


with tempfile.TemporaryDirectory() as directory:
    run(Path(directory))
