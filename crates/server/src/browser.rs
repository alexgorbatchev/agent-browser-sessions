use crate::{desktop::Display, devtools::DevTools};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    ffi::{OsStr, OsString},
    io::ErrorKind,
    net::SocketAddr,
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    process::{Child, Command},
    sync::Mutex,
    time::{sleep, timeout},
};

pub struct Browser {
    child: Child,
    devtools: Mutex<DevTools>,
    session: String,
    debugger: Option<(SocketAddr, tempfile::TempDir)>,
    pub display: Display,
}

#[derive(Deserialize)]
pub struct Page {
    pub url: String,
    pub challenge: bool,
    pub ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementError {
    WrongOrigin,
    NotFound,
    NotClickable,
    NotEditable,
    WaitTimeout,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EvalError {
    WrongOrigin,
    Unserializable,
    TooLarge,
    Exception(String),
}

fn parse_element_error(code: Option<&str>) -> ElementError {
    match code {
        Some("wrong_origin") => ElementError::WrongOrigin,
        Some("not_found") => ElementError::NotFound,
        Some("not_editable") => ElementError::NotEditable,
        _ => ElementError::NotClickable,
    }
}

fn exception_message(details: &Value) -> String {
    let raw = details["exception"]["description"]
        .as_str()
        .or_else(|| details["text"].as_str())
        .unwrap_or("JavaScript evaluation threw an exception");
    let single_line = raw.lines().next().unwrap_or(raw).trim();
    let mut clipped: String = single_line.chars().take(512).collect();
    if clipped.is_empty() {
        clipped = "JavaScript evaluation threw an exception".into();
    }
    clipped
}

const PAGE_STATE: &str = r#"
    const visible = e => !!e && e.getClientRects().length > 0;
    const challenge = [...document.querySelectorAll('input[type=password],input[autocomplete=one-time-code],iframe[src^="https://challenges.cloudflare.com/"]')].some(visible)
        || !!document.querySelector('script[src^="/cdn-cgi/challenge-platform/"]');
    return {url: document.documentURI.startsWith('chrome-error:') ? document.documentURI : location.href,
            challenge, ready: !arguments[0] || visible(document.querySelector(arguments[0]))};
"#;

// The broker holds the data directory lock and serializes launches for each profile.
// Chromium can recover its own dead processes, but refuses locks from a former container.
async fn clear_retired_container_lock(profile: &Path) -> Result<()> {
    let lock = profile.join("SingletonLock");
    let target = match tokio::fs::read_link(&lock).await {
        Ok(target) => target,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::InvalidInput) => {
            return Ok(());
        }
        Err(error) => return Err(error).context("read Chromium singleton lock"),
    };
    let Some((host, pid)) = target.to_str().and_then(|target| target.rsplit_once('-')) else {
        return Ok(());
    };
    if host.is_empty()
        || host.contains('/')
        || !pid.parse::<u32>().is_ok_and(|pid| pid > 0)
        || host
            == tokio::fs::read_to_string("/proc/sys/kernel/hostname")
                .await?
                .trim()
    {
        return Ok(());
    }
    let socket = profile.join("SingletonSocket");
    match timeout(
        Duration::from_millis(250),
        tokio::net::UnixStream::connect(socket),
    )
    .await
    {
        Ok(Err(error))
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) => {}
        _ => return Ok(()),
    }
    // Only remove Chromium's own links. The profile and the link targets stay untouched.
    for entry in ["SingletonCookie", "SingletonSocket", "SingletonLock"] {
        let path = profile.join(entry);
        match tokio::fs::symlink_metadata(&path).await {
            Ok(metadata) if metadata.is_symlink() => tokio::fs::remove_file(path).await?,
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("inspect Chromium singleton entry"),
        }
    }
    Ok(())
}

const SEED_FILE: &str = ".clearcote-seed";
const PAGE_POLL_INTERVAL: Duration = Duration::from_millis(150);
pub const DEFAULT_ACTION_WAIT_MS: u64 = 8_000;
pub const MAX_ACTION_WAIT_MS: u64 = 15_000;
pub const DEFAULT_WAIT_MS: u64 = 10_000;
pub const MAX_WAIT_MS: u64 = 30_000;
pub const DEFAULT_EVAL_TIMEOUT_MS: u64 = 15_000;
pub const MAX_EVAL_TIMEOUT_MS: u64 = 30_000;
const MAX_EVAL_RESULT_BYTES: usize = 256 * 1024;
pub const CHECK_READY_WAIT: Duration = Duration::from_secs(8);
pub const GUEST_CHECK_WAIT: Duration = Duration::from_secs(4);

async fn profile_seed(profile: &Path) -> Result<String> {
    let path = profile.join(SEED_FILE);
    match tokio::fs::read_to_string(&path).await {
        Ok(saved) if !saved.trim().is_empty() => return Ok(saved.trim().to_owned()),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("read browser fingerprint seed"),
    }
    let seed = format!("cc-{}", &uuid::Uuid::new_v4().simple().to_string()[..16]);
    let tmp = profile.join(format!("{SEED_FILE}.{}.tmp", uuid::Uuid::new_v4().simple()));
    tokio::fs::write(&tmp, format!("{seed}\n")).await?;
    tokio::fs::rename(&tmp, &path).await?;
    Ok(seed)
}

fn bundled_fontconfig(executable: &OsStr) -> Option<OsString> {
    let resolved = std::fs::canonicalize(executable).ok()?;
    let config = resolved.parent()?.join("fonts").join("fonts.conf");
    config.is_file().then(|| config.into_os_string())
}

fn fontconfig_file(executable: &OsStr) -> Option<OsString> {
    std::env::var_os("FONTCONFIG_FILE")
        .filter(|value| !value.is_empty())
        .or_else(|| bundled_fontconfig(executable))
}

fn configured_timezone(raw: Option<String>) -> Option<String> {
    let value = raw?.trim().to_owned();
    let valid = !value.is_empty()
        && value.len() <= 64
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/_+-:".contains(&byte));
    valid.then_some(value)
}

impl Browser {
    pub async fn visual(&self, action: crate::visual::VisualAction) -> Result<Vec<u8>> {
        crate::visual::run(&self.display.name, &self.display.authority, action).await
    }

    pub async fn launch(profile: &Path, proxy: SocketAddr) -> Result<Self> {
        Self::launch_profile(profile, proxy, false).await
    }

    pub async fn launch_profile(
        profile: &Path,
        proxy: SocketAddr,
        programmatic: bool,
    ) -> Result<Self> {
        tokio::fs::create_dir_all(profile).await?;
        let profile = tokio::fs::canonicalize(profile).await?;
        clear_retired_container_lock(&profile).await?;
        let seed = profile_seed(&profile).await?;
        let display = Display::start().await?;
        let active_port = profile.join("DevToolsActivePort");
        match tokio::fs::remove_file(&active_port).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("clear stale Chromium debugging port"),
        }

        let executable = std::env::var_os("SESSIONS_CHROMIUM").unwrap_or_else(|| "chromium".into());
        let mut command = Command::new(&executable);
        command
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("DISPLAY", &display.name)
            .env("XAUTHORITY", &display.authority)
            .args([
                "--remote-debugging-pipe",
                "--ozone-platform=x11",
                "--window-position=0,0",
                "--window-size=1280,800",
                "--force-device-scale-factor=1",
                "--fingerprint-platform=windows",
                "--fingerprint-screen-width=1280",
                "--fingerprint-screen-height=840",
                "--fingerprint-avail-width=1280",
                "--fingerprint-avail-height=800",
                "--fingerprint-device-pixel-ratio=1",
                "--enable-features=WebBluetooth",
                "--use-gl=angle",
                "--use-angle=swiftshader",
                "--enable-unsafe-swiftshader",
                "--ignore-gpu-blocklist",
                "--no-first-run",
                "--no-default-browser-check",
                "--restore-last-session",
                "--disable-sync",
                "--disable-extensions",
                "--disable-background-networking",
                "--disable-dev-shm-usage",
                "--disable-quic",
                "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
                "--proxy-bypass-list=<-loopback>",
            ])
            .arg(format!("--fingerprint={seed}"))
            .arg(format!("--proxy-server=http://{proxy}"))
            .arg(format!("--user-data-dir={}", profile.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(fontconfig) = fontconfig_file(&executable) {
            command.env("FONTCONFIG_FILE", fontconfig);
        }
        if let Some(timezone) = configured_timezone(std::env::var("TZ").ok()) {
            command
                .env("TZ", &timezone)
                .arg(format!("--timezone={timezone}"));
        }
        if programmatic {
            command.arg("--remote-debugging-port=0");
        }
        let (mut child, mut devtools) = DevTools::launch(command)?;
        let started = Instant::now();
        let target = loop {
            let pages = page_targets(&mut devtools).await?;
            if let Some(target) = pages.into_iter().next() {
                break target;
            }
            ensure!(
                child.try_wait()?.is_none(),
                "Chromium exited during startup"
            );
            ensure!(
                started.elapsed() < Duration::from_secs(8),
                "Chromium did not open a page"
            );
            sleep(Duration::from_millis(60)).await;
        };
        let attached = devtools
            .call(
                None,
                "Target.attachToTarget",
                json!({"targetId":target,"flatten":true}),
            )
            .await?;
        let session = attached["sessionId"]
            .as_str()
            .context("Chromium did not attach to its page")?
            .to_owned();
        devtools
            .call(Some(&session), "Page.enable", json!({}))
            .await?;
        devtools
            .call(
                Some(&session),
                "Page.setLifecycleEventsEnabled",
                json!({"enabled":true}),
            )
            .await?;
        let debugger = if programmatic {
            let port = tokio::fs::read_to_string(active_port)
                .await?
                .lines()
                .next()
                .context("Chromium did not report its debugging port")?
                .parse::<u16>()?;
            ensure!(port != 0, "Chromium reported an invalid debugging port");
            Some((
                SocketAddr::from(([127, 0, 0, 1], port)),
                tempfile::Builder::new().prefix("ab-").tempdir()?,
            ))
        } else {
            None
        };
        Ok(Self {
            child,
            devtools: Mutex::new(devtools),
            session,
            debugger,
            display,
        })
    }

    pub async fn agent_browser(
        &self,
        lease: &str,
        action: crate::programmatic::Action,
    ) -> Result<Value> {
        let (debugger, home) = self
            .debugger
            .as_ref()
            .context("programmatic tools are disabled")?;
        anyhow::ensure!(
            self.single_tab().await?,
            "programmatic tools require one browser tab"
        );
        let endpoint = format!("http://{debugger}");
        crate::programmatic::run(home.path(), &endpoint, lease, action).await
    }

    pub async fn single_tab(&self) -> Result<bool> {
        let mut devtools = self.devtools.lock().await;
        Ok(page_targets(&mut devtools).await?.len() == 1)
    }

    pub fn alive(&mut self) -> bool {
        self.devtools.get_mut().healthy
            && matches!(self.child.try_wait(), Ok(None))
            && self.display.alive()
    }

    pub async fn close(mut self) {
        if let Some(pid) = self
            .child
            .id()
            .and_then(|pid| rustix::process::Pid::from_raw(pid as i32))
        {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        }
        if timeout(Duration::from_secs(3), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
        self.display.close().await;
    }

    async fn cmd(&self, method: &str, params: Value) -> Result<Value> {
        self.devtools
            .lock()
            .await
            .call(Some(&self.session), method, params)
            .await
    }

    async fn script(&self, script: &str, args: Value) -> Result<Value> {
        let expression = format!("(function() {{ {script} }}).apply(null, {args})");
        let result = self
            .cmd(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                }),
            )
            .await?;
        ensure!(
            result.get("exceptionDetails").is_none(),
            "browser page operation failed"
        );
        Ok(result["result"]["value"].clone())
    }

    pub async fn navigate(&self, url: &str) -> Result<()> {
        let mut devtools = self.devtools.lock().await;
        let result = devtools
            .call(Some(&self.session), "Page.navigate", json!({"url":url}))
            .await?;
        ensure!(
            result.get("errorText").is_none() && result["isDownload"] != true,
            "Chromium navigation failed"
        );
        if let Some(loader) = result["loaderId"].as_str() {
            devtools.wait_for_document(&self.session, loader).await?;
        }
        Ok(())
    }
    pub async fn page(&self, ready: &str) -> Result<Page> {
        let state = self.script(PAGE_STATE, json!([ready])).await?;
        Ok(serde_json::from_value(state)?)
    }
    pub async fn wait_for_page(&self, ready: &str, max_wait: Duration) -> Result<Page> {
        let deadline = Instant::now() + max_wait;
        loop {
            match self.page(ready).await {
                Ok(page) => {
                    let settled = page.challenge
                        || page.url.starts_with("chrome-error:")
                        || (!ready.is_empty() && page.ready);
                    if settled || Instant::now() >= deadline {
                        return Ok(page);
                    }
                }
                Err(error) => {
                    if !self.devtools.lock().await.healthy || Instant::now() >= deadline {
                        return Err(error);
                    }
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            sleep(remaining.min(PAGE_POLL_INTERVAL)).await;
        }
    }
    pub async fn read(&self, origin: &str, selector: &str) -> Result<(Value, bool)> {
        // Read content and validate the precise document in one renderer turn.
        let script = format!("const page = (() => {{{PAGE_STATE}}})();
            if (page.challenge || page.url.startsWith('chrome-error:') || location.origin !== arguments[1]) return null;
            return {{ready:page.ready, page:{{title:document.title,text:(document.body?.innerText||'').slice(0,64000),url:location.href}}}};");
        let result = self.script(&script, json!([selector, origin])).await?;
        anyhow::ensure!(!result.is_null(), "page changed during read");
        Ok((
            result["page"].clone(),
            !selector.is_empty() && result["ready"] == true,
        ))
    }
    pub async fn check_candidates(&self, origin: &str) -> Result<Value> {
        let script = format!(
            r#"const page = (() => {{{PAGE_STATE}}})();
            if (page.challenge || page.url.startsWith('chrome-error:') || location.origin !== arguments[1]) return null;
            const controls = document.querySelectorAll("a[id],button[id],[aria-label],[data-testid]");
            const candidates = new Map();
            for (const node of controls) {{
                if (!node.getClientRects().length || node.matches("input,textarea,[contenteditable]")) continue;
                const label = (node.getAttribute("aria-label") || node.innerText || "").trim().slice(0, 120);
                for (const name of ["data-testid", "aria-label", "id"]) {{
                    const value = node.getAttribute(name);
                    if (!value || value.length > 128) continue;
                    const selector = node.localName + "[" + name + '="' + CSS.escape(value) + '"]';
                    if (!candidates.has(selector)) candidates.set(selector, {{selector, label}});
                }}
                if (candidates.size >= 100) break;
            }}
            return {{url:location.href, candidates:Array.from(candidates.values()).slice(0, 100)}};"#,
        );
        let result = self.script(&script, json!(["", origin])).await?;
        anyhow::ensure!(!result.is_null(), "page changed during inspection");
        Ok(result)
    }
    pub async fn click(
        &self,
        selector: &str,
        origin: &str,
        wait: Duration,
    ) -> Result<std::result::Result<(), ElementError>> {
        let deadline = Instant::now() + wait;
        loop {
            let point = self
                .script(
                    r#"
            if (location.origin !== arguments[1]) return {error: "wrong_origin"};
            let node;
            try { node = document.querySelector(arguments[0]); } catch { return {error: "not_found"}; }
            if (!node) return {error: "not_found"};
            if (node.matches(":disabled") || !node.getClientRects().length) return {error: "not_clickable"};
            node.scrollIntoView({block:"center", inline:"center", behavior:"instant"});
            const rect = node.getClientRects()[0];
            const x = Math.floor((Math.max(0, rect.left) + Math.min(innerWidth, rect.right)) / 2);
            const y = Math.floor((Math.max(0, rect.top) + Math.min(innerHeight, rect.bottom)) / 2);
            return node.contains(document.elementFromPoint(x, y)) ? {x,y} : {error: "not_clickable"};
        "#,
                    json!([selector, origin]),
                )
                .await?;
            if let (Some(x), Some(y)) = (point["x"].as_i64(), point["y"].as_i64()) {
                self.pointer(i32::try_from(x)?, i32::try_from(y)?).await?;
                return Ok(Ok(()));
            }
            let err = parse_element_error(point["error"].as_str());
            if err == ElementError::WrongOrigin || Instant::now() >= deadline {
                return Ok(Err(err));
            }
            sleep(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(PAGE_POLL_INTERVAL),
            )
            .await;
        }
    }

    pub async fn fill(
        &self,
        selector: &str,
        text: &str,
        origin: &str,
        wait: Duration,
    ) -> Result<std::result::Result<(), ElementError>> {
        // Restrict fills to ordinary text controls in the approved document.
        let deadline = Instant::now() + wait;
        loop {
            let result = self
                .script(
                    r#"
          if (location.origin !== arguments[2]) return "wrong_origin";
          let el;
          try { el = document.querySelector(arguments[0]); } catch { return "not_found"; }
          if (!el) return "not_found";
          const isTextInput = el instanceof HTMLInputElement &&
            ["text","search","tel","url","email","number"].includes(el.type);
          if ((!isTextInput && !(el instanceof HTMLTextAreaElement)) ||
              el.readOnly || el.disabled || !el.getClientRects().length) return "not_editable";
          el.scrollIntoView({block:"center", inline:"center", behavior:"instant"});
          el.focus();
          const proto = isTextInput ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
          Object.getOwnPropertyDescriptor(proto, "value").set.call(el, arguments[1]);
          el.dispatchEvent(new Event("input", {bubbles:true}));
          el.dispatchEvent(new Event("change", {bubbles:true}));
          return "ok";
        "#,
                    json!([selector, text, origin]),
                )
                .await?;
            if result == "ok" {
                return Ok(Ok(()));
            }
            let err = parse_element_error(result.as_str());
            if err != ElementError::NotFound || Instant::now() >= deadline {
                return Ok(Err(err));
            }
            sleep(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(PAGE_POLL_INTERVAL),
            )
            .await;
        }
    }

    pub async fn wait_until(
        &self,
        origin: &str,
        selector: Option<&str>,
        text: Option<&str>,
        wait: Duration,
    ) -> Result<std::result::Result<Value, ElementError>> {
        if selector.is_none() && text.is_none() {
            sleep(wait).await;
            return Ok(Ok(json!({"ok": true})));
        }
        let script = format!(
            r#"const page = (() => {{{PAGE_STATE}}})();
            if (page.challenge || page.url.startsWith('chrome-error:') || location.origin !== arguments[1]) return {{state: "interrupted", url: page.url}};
            let selOk = true;
            if (arguments[2]) {{
                let el;
                try {{ el = document.querySelector(arguments[2]); }} catch {{ return {{state: "not_found", url: page.url}}; }}
                selOk = !!el && el.getClientRects().length > 0;
            }}
            const textOk = !arguments[3] || (document.body?.innerText || '').includes(arguments[3]);
            return {{state: selOk && textOk ? "matched" : "waiting", url: page.url}};"#
        );
        let deadline = Instant::now() + wait;
        loop {
            let reply = self
                .script(
                    &script,
                    json!(["", origin, selector.unwrap_or(""), text.unwrap_or("")]),
                )
                .await?;
            match reply["state"].as_str() {
                Some("matched") => {
                    return Ok(Ok(json!({"ok": true, "url": reply["url"]})));
                }
                Some("interrupted") => {
                    return Ok(Ok(json!({"ok": false, "url": reply["url"]})));
                }
                Some("not_found") => return Ok(Err(ElementError::NotFound)),
                _ => {}
            }
            if Instant::now() >= deadline {
                return Ok(Err(ElementError::WaitTimeout));
            }
            sleep(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(PAGE_POLL_INTERVAL),
            )
            .await;
        }
    }

    pub async fn eval(
        &self,
        script: &str,
        origin: &str,
        timeout_ms: u64,
    ) -> Result<std::result::Result<Value, EvalError>> {
        let origin_json = serde_json::to_string(origin)?;
        let expression = format!(
            r#"(async () => {{
                if (location.origin !== {origin_json}) return {{ __abs_err: "wrong_origin" }};
                const __run = async () => {{
{script}
                }};
                const __timer = new Promise((_, reject) => setTimeout(() => reject(new Error("evaluation timed out")), {timeout_ms}));
                const __val = await Promise.race([__run(), __timer]);
                const __out = __val === undefined ? null : __val;
                try {{ JSON.stringify(__out); }} catch {{ return {{ __abs_err: "unserializable" }}; }}
                return {{ __abs_ok: true, value: __out }};
            }})()"#
        );
        let result = self
            .devtools
            .lock()
            .await
            .call_with_timeout(
                Some(&self.session),
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true,
                    "timeout": timeout_ms,
                }),
                Duration::from_millis(timeout_ms.saturating_add(3_000)),
            )
            .await?;
        if let Some(details) = result.get("exceptionDetails") {
            return Ok(Err(EvalError::Exception(exception_message(details))));
        }
        let envelope = &result["result"]["value"];
        match envelope["__abs_err"].as_str() {
            Some("wrong_origin") => return Ok(Err(EvalError::WrongOrigin)),
            Some("unserializable") => return Ok(Err(EvalError::Unserializable)),
            _ => {}
        }
        let value = envelope["value"].clone();
        if serde_json::to_vec(&value)?.len() > MAX_EVAL_RESULT_BYTES {
            return Ok(Err(EvalError::TooLarge));
        }
        Ok(Ok(value))
    }
    pub async fn pointer(&self, x: i32, y: i32) -> Result<()> {
        self.cmd(
            "Input.dispatchMouseEvent",
            json!({"type":"mouseMoved","x":x,"y":y}),
        )
        .await?;
        for kind in ["mousePressed", "mouseReleased"] {
            self.cmd(
                "Input.dispatchMouseEvent",
                json!({
                    "type":kind,"x":x,"y":y,"button":"left","clickCount":1
                }),
            )
            .await?;
        }
        Ok(())
    }

    pub async fn text(&self, text: &str) -> Result<()> {
        self.cmd("Input.insertText", json!({"text":text})).await?;
        Ok(())
    }

    pub async fn key(&self, key: &str) -> Result<()> {
        let code = match key {
            "Enter" => 13,
            "Tab" => 9,
            "Backspace" => 8,
            "Escape" => 27,
            "ArrowLeft" => 37,
            "ArrowUp" => 38,
            "ArrowRight" => 39,
            "ArrowDown" => 40,
            "Delete" => 46,
            _ => bail!("unsupported key"),
        };
        for kind in ["rawKeyDown", "keyUp"] {
            self.cmd(
                "Input.dispatchKeyEvent",
                json!({
                    "type":kind,"key":key,"code":key,"windowsVirtualKeyCode":code
                }),
            )
            .await?;
        }
        Ok(())
    }

    pub async fn scroll(
        &self,
        x: i32,
        y: i32,
        selector: Option<&str>,
        origin: &str,
    ) -> Result<std::result::Result<(), ElementError>> {
        let Some(selector) = selector else {
            self.script("window.scrollBy(arguments[0],arguments[1]);", json!([x, y]))
                .await?;
            return Ok(Ok(()));
        };
        let status = self
            .script(
                r#"
                if (location.origin !== arguments[3]) return "wrong_origin";
                let el;
                try { el = document.querySelector(arguments[0]); } catch { return "not_found"; }
                if (!el) return "not_found";
                el.scrollBy(arguments[1], arguments[2]);
                return "ok";
                "#,
                json!([selector, x, y, origin]),
            )
            .await?;
        if status == "ok" {
            Ok(Ok(()))
        } else {
            Ok(Err(parse_element_error(status.as_str())))
        }
    }
    pub async fn screenshot(&self, thumbnail: bool) -> Result<Vec<u8>> {
        let mut params = json!({"format":"png","captureBeyondViewport":false});
        if thumbnail {
            params["clip"] = self.script(
                "return {x:scrollX,y:scrollY,width:innerWidth,height:innerHeight,scale:Math.min(1,360/innerWidth)};",
                json!([]),
            ).await?;
        }
        let capture = self.cmd("Page.captureScreenshot", params).await?;
        Ok(STANDARD.decode(
            capture["data"]
                .as_str()
                .context("browser frame unavailable")?,
        )?)
    }
}

async fn page_targets(devtools: &mut DevTools) -> Result<Vec<String>> {
    let result = devtools
        .call(
            None,
            "Target.getTargets",
            json!({
                "filter": [{"type":"page"},{"exclude":true}]
            }),
        )
        .await?;
    extract_page_targets(&result)
}

fn extract_page_targets(result: &Value) -> Result<Vec<String>> {
    let targets = result["targetInfos"]
        .as_array()
        .context("Chromium did not report its tabs")?;
    targets
        .iter()
        .filter(|target| {
            !target["url"]
                .as_str()
                .is_some_and(|url| url.starts_with("devtools://"))
        })
        .map(|target| {
            target["targetId"]
                .as_str()
                .map(str::to_owned)
                .context("Chromium tab has no target ID")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn recovers_retired_container_lock_without_touching_live_or_regular_files() -> Result<()>
    {
        let profile = tempfile::tempdir()?;
        let dir = profile.path();
        let socket = dir.join("live.sock");
        let listener = tokio::net::UnixListener::bind(&socket)?;
        std::os::unix::fs::symlink("retired-container-2315", dir.join("SingletonLock"))?;
        std::os::unix::fs::symlink(&socket, dir.join("SingletonSocket"))?;
        tokio::fs::write(dir.join("SingletonCookie"), "untouched").await?;

        clear_retired_container_lock(dir).await?;
        assert!(dir.join("SingletonLock").is_symlink());
        assert!(dir.join("SingletonSocket").is_symlink());

        drop(listener);
        clear_retired_container_lock(dir).await?;
        assert!(!dir.join("SingletonLock").is_symlink());
        assert!(!dir.join("SingletonSocket").is_symlink());
        assert!(socket.exists());
        assert_eq!(
            tokio::fs::read_to_string(dir.join("SingletonCookie")).await?,
            "untouched"
        );
        Ok(())
    }

    #[tokio::test]
    async fn persists_clearcote_fingerprint_seed_per_profile() -> Result<()> {
        let profile = tempfile::tempdir()?;
        let first = profile_seed(profile.path()).await?;
        assert!(first.starts_with("cc-"));
        assert_eq!(first.len(), 19);
        assert_eq!(profile_seed(profile.path()).await?, first);

        tokio::fs::write(profile.path().join(SEED_FILE), "   \n").await?;
        let regenerated = profile_seed(profile.path()).await?;
        assert!(regenerated.starts_with("cc-"));
        assert_ne!(regenerated, first);
        Ok(())
    }

    #[test]
    fn discovers_bundled_clearcote_fontconfig() -> Result<()> {
        let root = tempfile::tempdir()?;
        let chrome = root.path().join("chrome");
        std::fs::write(&chrome, b"")?;
        assert_eq!(bundled_fontconfig(chrome.as_os_str()), None);

        let fonts = root.path().join("fonts");
        std::fs::create_dir(&fonts)?;
        let conf = fonts.join("fonts.conf");
        std::fs::write(&conf, b"<fontconfig/>")?;
        assert_eq!(
            bundled_fontconfig(chrome.as_os_str()),
            Some(std::fs::canonicalize(&conf)?.into_os_string())
        );
        Ok(())
    }

    #[test]
    fn ignores_devtools_targets_when_counting_page_tabs() -> Result<()> {
        let targets = extract_page_targets(&json!({
            "targetInfos": [
                {"targetId": "tab-1", "type": "page", "url": "https://app.rippling.com/dashboard"},
                {"targetId": "dt-1", "type": "page", "url": "devtools://devtools/bundled/devtools_app.html"}
            ]
        }))?;
        assert_eq!(targets, vec!["tab-1"]);
        Ok(())
    }

    #[test]
    fn formats_eval_exception_messages() {
        assert_eq!(
            exception_message(
                &json!({"exception": {"description": "ReferenceError: x is not defined\n    at <anonymous>:1:1"}})
            ),
            "ReferenceError: x is not defined"
        );
        assert_eq!(exception_message(&json!({"text": "Uncaught"})), "Uncaught");
        assert_eq!(
            exception_message(&json!({})),
            "JavaScript evaluation threw an exception"
        );
    }

    #[test]
    fn parses_element_error_codes() {
        assert_eq!(
            parse_element_error(Some("wrong_origin")),
            ElementError::WrongOrigin
        );
        assert_eq!(
            parse_element_error(Some("not_found")),
            ElementError::NotFound
        );
        assert_eq!(
            parse_element_error(Some("not_editable")),
            ElementError::NotEditable
        );
        assert_eq!(
            parse_element_error(Some("not_clickable")),
            ElementError::NotClickable
        );
        assert_eq!(parse_element_error(None), ElementError::NotClickable);
    }

    #[test]
    fn validates_configured_timezone() {
        assert_eq!(
            configured_timezone(Some(" America/Los_Angeles ".into())),
            Some("America/Los_Angeles".into())
        );
        assert_eq!(
            configured_timezone(Some("Etc/GMT+8".into())),
            Some("Etc/GMT+8".into())
        );
        assert_eq!(configured_timezone(None), None);
        assert_eq!(configured_timezone(Some("".into())), None);
        assert_eq!(configured_timezone(Some("--bad".into())), None);
        assert_eq!(
            configured_timezone(Some("America/Los Angeles".into())),
            None
        );
    }

    #[tokio::test]
    #[ignore = "requires the packaged Chromium, TigerVNC, agent-browser and Xvfb"]
    async fn visual_and_programmatic_input_share_a_browser() -> Result<()> {
        let profile = tempfile::tempdir()?;
        let browser = Browser::launch_profile(profile.path(), "127.0.0.1:9".parse()?, true).await?;
        let result = async {
            browser.navigate("data:text/html,<input aria-label=Memo style='width:240px;height:120px'><button onclick=\"document.title='Clicked'\">Apply</button>").await?;
            // X11 can still be painting the first frame after navigation completes.
            timeout(Duration::from_secs(3), async {
                loop {
                    browser.visual(crate::visual::VisualAction::Click { x: 90, y: 140 }).await?;
                    let focused = browser.script(
                        "return document.activeElement === document.querySelector('input')",
                        json!([]),
                    ).await?;
                    if focused == true {
                        break Ok::<_, anyhow::Error>(());
                    }
                }
            }).await.context("focus the input through TigerVNC")??;
            browser.visual(crate::visual::VisualAction::Type { text: "hello".into() }).await?;
            let value = browser.script("return document.querySelector('input').value", json!([])).await?;
            assert_eq!(value, "hello");
            let lease = uuid::Uuid::new_v4().to_string();
            let reply = browser
                .agent_browser(
                    &lease,
                    crate::programmatic::Action::Snapshot {
                        selector: None,
                        compact: false,
                        depth: None,
                        interactive: true,
                    },
                )
                .await?;
            let snapshot = reply["snapshot"].as_str().context("missing snapshot")?;
            let button = snapshot.lines().find(|line| line.contains("Apply")).context("missing Apply button")?;
            let (_, reference) = button.split_once("[ref=").context("missing button reference")?;
            let (reference, _) = reference.split_once(']').context("invalid button reference")?;
            let action = crate::programmatic::Action::Click { reference: format!("@{reference}") };
            assert!(action.validate());
            browser.agent_browser(&lease, action).await?;
            assert_eq!(browser.script("return document.title", json!([])).await?, "Clicked");
            Ok(())
        }.await;
        browser.close().await;
        result
    }
}
