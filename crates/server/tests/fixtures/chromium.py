#!/usr/bin/env python3
"""A deterministic CDP pipe peer for the broker HTTP integration tests."""
import base64
import json
import os
import sys

FRAME = base64.b64encode(b"\x89PNG\r\n\x1a\nfixture").decode()
assert "--remote-debugging-pipe" in sys.argv and "--no-sandbox" not in sys.argv
assert "--enable-automation" not in sys.argv
assert "--fingerprint-platform=windows" in sys.argv
assert "--fingerprint-screen-width=1280" in sys.argv
assert "--fingerprint-screen-height=840" in sys.argv
assert "--fingerprint-avail-width=1280" in sys.argv
assert "--fingerprint-avail-height=800" in sys.argv
assert "--fingerprint-device-pixel-ratio=1" in sys.argv
assert any(arg.startswith("--fingerprint=cc-") and len(arg) == len("--fingerprint=cc-") + 16 for arg in sys.argv)
assert any(arg.startswith("--proxy-server=http://127.0.0.1:") for arg in sys.argv)
guest = any(arg.startswith("--user-data-dir=") and "/sessions-check-" in arg for arg in sys.argv)
if "--remote-debugging-port=0" in sys.argv:
    for arg in sys.argv:
        if arg.startswith("--user-data-dir="):
            profile_dir = arg.split("=", 1)[1]
            with open(os.path.join(profile_dir, "DevToolsActivePort"), "w", encoding="utf-8") as f:
                f.write("9222\n/devtools/browser/fixture\n")
            break
url = "about:blank"
loader = 0
polls = 0


def script(expression):
    global polls
    if "__abs_ok" in expression:
        if "throw " in expression:
            return {"__exception__": "ReferenceError: boom is not defined"}
        if "circular" in expression:
            return {"__abs_err": "unserializable"}
        return {"__abs_ok": True, "value": {"count": 2}}
    body, args = expression.rsplit("}).apply(null, ", 1)
    args = json.loads(args[:-1])
    if "const challenge" in body:
        if "selOk" in body:
            matched = args[2] != ".never" and args[3] != "missing-text"
            return {"state": "matched" if matched else "waiting", "url": url}
        ready = args[0] != ".missing" and "/signed-out" not in url
        challenge = "/signed-out" in url
        if args[0] == ".account-only":
            polls += 1
            if guest:
                ready = False
                challenge = polls >= 2
            else:
                ready = url.endswith("/account") and polls >= 3
        if "document.body?.innerText" in body:
            return {"page": {"text": "Orders", "url": url, "title": "Account"}, "ready": ready}
        if "const controls" in body:
            if challenge or not url.startswith(args[1] + "/"):
                return None
            return {"url": url, "candidates": [{"selector": ".account-only", "label": "Account"}]}
        return {"url": "chrome-error://chromewebdata" if "/unreachable" in url else url,
                "ready": ready, "challenge": challenge}
    if "scale:Math.min" in body:
        return {"x": 0, "y": 0, "width": 1280, "height": 800, "scale": 0.25}
    if "window.scrollBy" in body:
        return None
    if "el.scrollBy" in body:
        return "ok" if args[0] == ".list" else "not_found"
    if "HTMLInputElement" in body:
        if args[0] == "#memo":
            return "ok"
        if args[0] == ".missing":
            return "not_found"
        return "not_editable"
    if "scrollIntoView" in body:
        return {"x": 24, "y": 24} if args == ["a", "https://example.org"] else {"error": "not_clickable"}
    raise AssertionError(body)


def send(message):
    output.write(json.dumps(message).encode() + b"\0")


def handle(request):
    global url, loader, polls
    method, params = request["method"], request["params"]
    if method == "Target.getTargets":
        return {"targetInfos": [{"targetId": "tab", "type": "page"}]}
    if method == "Target.attachToTarget":
        assert params == {"targetId": "tab", "flatten": True}
        return {"sessionId": "attached"}
    assert request["sessionId"] == "attached"
    if method == "Page.navigate":
        url = params["url"]
        loader += 1
        polls = 0
        send({"sessionId": "attached", "method": "Page.lifecycleEvent",
              "params": {"name": "DOMContentLoaded", "loaderId": str(loader)}})
        return {"loaderId": str(loader)}
    if method == "Runtime.evaluate":
        val = script(params["expression"])
        if isinstance(val, dict) and "__exception__" in val:
            return {"exceptionDetails": {"exception": {"description": val["__exception__"]}}}
        return {"result": {"value": val}}
    if method == "Page.captureScreenshot":
        return {"data": FRAME}
    if method in ("Page.enable", "Page.setLifecycleEventsEnabled", "Input.dispatchMouseEvent",
                  "Input.dispatchKeyEvent", "Input.insertText"):
        return {}
    raise AssertionError(method)


with os.fdopen(3, "rb") as source, os.fdopen(4, "wb", buffering=0) as output:
    frame = b""
    while chunk := source.read1(4096):
        messages = (frame + chunk).split(b"\0")
        frame = messages.pop()
        for message in messages:
            command = json.loads(message)
            send({"id": command["id"], "result": handle(command)})
