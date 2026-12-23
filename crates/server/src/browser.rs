use crate::{desktop::Display, devtools::DevTools};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::{OsStr, OsString},
    io::ErrorKind,
    net::SocketAddr,
    path::Path,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    process::{Child, Command},
    sync::broadcast,
    time::{sleep, timeout},
};

pub const MOBILE_MIN_WIDTH: u32 = 280;
pub const MOBILE_MAX_WIDTH: u32 = 1280;
pub const MOBILE_MIN_HEIGHT: u32 = 240;
pub const MOBILE_MAX_HEIGHT: u32 = 800;

pub struct Browser {
    child: Child,
    devtools: DevTools,
    primary_target: String,
    session: String,
    mobile_override: Arc<AtomicBool>,
    debugger: Option<(SocketAddr, tempfile::TempDir)>,
    pub display: Display,
}

#[derive(Clone)]
pub struct MobileBridge {
    devtools: DevTools,
    primary_target: String,
    primary_session: String,
    mobile_override: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TabInfo {
    pub id: String,
    pub title: String,
    pub url: String,
    pub primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageMeta {
    pub url: String,
    pub can_back: bool,
    pub can_forward: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SelectOption {
    pub index: usize,
    pub value: String,
    pub label: String,
    pub disabled: bool,
    pub selected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusInfo {
    None,
    Input {
        #[serde(rename = "inputType")]
        input_type: String,
        #[serde(rename = "inputMode")]
        input_mode: String,
        autocomplete: String,
        label: String,
        placeholder: String,
        #[serde(rename = "isPassword")]
        is_password: bool,
        #[serde(rename = "isMultiline")]
        is_multiline: bool,
    },
    Select {
        label: String,
        multiple: bool,
        options: Vec<SelectOption>,
    },
    Iframe {
        label: String,
    },
}

#[derive(Deserialize)]
pub struct Page {
    pub url: String,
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
    return {url: document.documentURI.startsWith('chrome-error:') ? document.documentURI : location.href,
            ready: !arguments[0] || visible(document.querySelector(arguments[0]))};
"#;

// The broker holds the data directory lock and serializes launches for each profile.
// Chromium can recover its own dead processes, but refuses locks from a former container.
async fn clear_retired_container_lock(profile: &Path, hostname: &Path) -> Result<()> {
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
        || host == tokio::fs::read_to_string(hostname).await?.trim()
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

const HOSTNAME_FILE: &str = "/proc/sys/kernel/hostname";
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
        clear_retired_container_lock(&profile, Path::new(HOSTNAME_FILE)).await?;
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
        let (mut child, devtools) = DevTools::launch(command)?;
        let started = Instant::now();
        let target = loop {
            let pages = page_targets(&devtools).await?;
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
                json!({"targetId":&target,"flatten":true}),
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
            devtools,
            primary_target: target,
            session,
            mobile_override: Arc::new(AtomicBool::new(false)),
            debugger,
            display,
        })
    }

    pub fn mobile_bridge(&self) -> MobileBridge {
        MobileBridge {
            devtools: self.devtools.clone(),
            primary_target: self.primary_target.clone(),
            primary_session: self.session.clone(),
            mobile_override: self.mobile_override.clone(),
        }
    }

    pub async fn ensure_desktop_viewport(&self) {
        if self.mobile_override.swap(false, Ordering::AcqRel) {
            let _ = self
                .devtools
                .call(Some(&self.session), "Page.stopScreencast", json!({}))
                .await;
            let _ = self
                .devtools
                .call(
                    Some(&self.session),
                    "Emulation.clearDeviceMetricsOverride",
                    json!({}),
                )
                .await;
        }
    }

    pub async fn agent_browser(
        &self,
        lease: &str,
        action: crate::programmatic::Action,
    ) -> Result<Value> {
        self.ensure_desktop_viewport().await;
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
        Ok(page_targets(&self.devtools).await?.len() == 1)
    }

    pub fn alive(&mut self) -> bool {
        self.devtools.is_healthy()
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
        let result = self
            .devtools
            .call(Some(&self.session), method, params)
            .await;
        if let Err(error) = &result
            && error
                .to_string()
                .contains("Session with given id not found")
        {
            self.devtools.mark_unhealthy();
        }
        result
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
        let result = self.cmd("Page.navigate", json!({"url":url})).await?;
        ensure!(
            result.get("errorText").is_none() && result["isDownload"] != true,
            "Chromium navigation failed"
        );
        if let Some(loader) = result["loaderId"].as_str() {
            self.devtools
                .wait_for_document(&self.session, loader)
                .await?;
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
                    let settled =
                        page.url.starts_with("chrome-error:") || (!ready.is_empty() && page.ready);
                    if settled || Instant::now() >= deadline {
                        return Ok(page);
                    }
                }
                Err(error) => {
                    if !self.devtools.is_healthy() || Instant::now() >= deadline {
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
            if (page.url.startsWith('chrome-error:') || location.origin !== arguments[1]) return null;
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
            if (page.url.startsWith('chrome-error:') || location.origin !== arguments[1]) return null;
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
            if (page.url.startsWith('chrome-error:') || location.origin !== arguments[1]) return {{state: "interrupted", url: page.url}};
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

const FOCUS_INSPECT_SCRIPT: &str = r#"
const activeIn = root => {
    let el = root && root.activeElement;
    while (el) {
        if (el.shadowRoot && el.shadowRoot.activeElement) {
            el = el.shadowRoot.activeElement;
            continue;
        }
        if (el.tagName === "IFRAME") {
            try {
                const inner = el.contentDocument && el.contentDocument.activeElement;
                if (inner && inner !== el.contentDocument.body) {
                    el = inner;
                    continue;
                }
            } catch {
                return el;
            }
        }
        break;
    }
    return el;
};
const el = activeIn(document);
if (!el || el === document.body || el === document.documentElement) return {kind: "none"};
const labelFor = node => {
    const aria = (node.getAttribute("aria-label") || "").trim();
    if (aria) return aria.slice(0, 80);
    if (node.id && node.ownerDocument) {
        try {
            const lbl = node.ownerDocument.querySelector('label[for="' + CSS.escape(node.id) + '"]');
            if (lbl && lbl.innerText.trim()) return lbl.innerText.trim().slice(0, 80);
        } catch {}
    }
    const parentLabel = node.closest && node.closest("label");
    if (parentLabel && parentLabel.innerText.trim()) return parentLabel.innerText.trim().slice(0, 80);
    return (node.placeholder || node.title || node.name || "").trim().slice(0, 80);
};
if (el.tagName === "SELECT" && !el.disabled) {
    const options = [];
    for (let i = 0; i < el.options.length && options.length < 500; i++) {
        const opt = el.options[i];
        const group = opt.parentElement && opt.parentElement.tagName === "OPTGROUP"
            ? (opt.parentElement.label || null) : null;
        options.push({
            index: i,
            value: String(opt.value || ""),
            label: String(opt.label || opt.text || opt.value || ""),
            disabled: !!opt.disabled || !!(group && opt.parentElement.disabled),
            selected: !!opt.selected,
            group,
        });
    }
    return {kind: "select", label: labelFor(el), multiple: !!el.multiple, options};
}
if (el.tagName === "IFRAME") {
    return {kind: "iframe", label: labelFor(el) || "Embedded field"};
}
const tag = el.tagName;
const nonText = new Set(["button","submit","reset","checkbox","radio","file","image","hidden","range","color"]);
const isInput = tag === "INPUT" && !nonText.has((el.type || "text").toLowerCase());
const isEditable = isInput || tag === "TEXTAREA" || !!el.isContentEditable;
if (!isEditable || el.readOnly || el.disabled) return {kind: "none"};
const rawType = isInput ? (el.type || "text").toLowerCase() : "text";
const inputType = ["text","email","password","tel","number","url","search"].includes(rawType) ? rawType : "text";
return {
    kind: "input",
    inputType,
    inputMode: String(el.inputMode || ""),
    autocomplete: String(el.getAttribute("autocomplete") || ""),
    label: labelFor(el),
    placeholder: String(el.placeholder || "").slice(0, 80),
    isPassword: inputType === "password",
    isMultiline: tag === "TEXTAREA" || !!el.isContentEditable,
};
"#;

const SELECT_APPLY_SCRIPT: &str = r#"
const activeIn = root => {
    let el = root && root.activeElement;
    while (el) {
        if (el.shadowRoot && el.shadowRoot.activeElement) { el = el.shadowRoot.activeElement; continue; }
        if (el.tagName === "IFRAME") {
            try {
                const inner = el.contentDocument && el.contentDocument.activeElement;
                if (inner && inner !== el.contentDocument.body) { el = inner; continue; }
            } catch { break; }
        }
        break;
    }
    return el;
};
const el = activeIn(document);
if (!el || el.tagName !== "SELECT" || el.disabled) return false;
const chosen = new Set(arguments[0]);
for (let i = 0; i < el.options.length; i++) {
    const opt = el.options[i];
    if (!opt.disabled) opt.selected = chosen.has(i);
}
el.dispatchEvent(new Event("input", {bubbles: true}));
el.dispatchEvent(new Event("change", {bubbles: true}));
return true;
"#;

pub fn clamp_mobile_viewport(width: u32, height: u32, dpr: f64) -> (u32, u32, f64) {
    let w = width.clamp(MOBILE_MIN_WIDTH, MOBILE_MAX_WIDTH);
    let h = height.clamp(MOBILE_MIN_HEIGHT, MOBILE_MAX_HEIGHT);
    let scale = if dpr.is_finite() {
        dpr.clamp(1.0, 2.0)
    } else {
        1.0
    };
    (w, h, scale)
}

fn cdp_key_spec(key: &str) -> Option<(&'static str, &'static str, i32, Option<&'static str>)> {
    match key {
        "Enter" => Some(("Enter", "Enter", 13, Some("\r"))),
        "Tab" => Some(("Tab", "Tab", 9, None)),
        "Backspace" => Some(("Backspace", "Backspace", 8, None)),
        "Escape" => Some(("Escape", "Escape", 27, None)),
        "ArrowLeft" => Some(("ArrowLeft", "ArrowLeft", 37, None)),
        "ArrowUp" => Some(("ArrowUp", "ArrowUp", 38, None)),
        "ArrowRight" => Some(("ArrowRight", "ArrowRight", 39, None)),
        "ArrowDown" => Some(("ArrowDown", "ArrowDown", 40, None)),
        "Delete" => Some(("Delete", "Delete", 46, None)),
        "Home" => Some(("Home", "Home", 36, None)),
        "End" => Some(("End", "End", 35, None)),
        "a" | "A" => Some(("a", "KeyA", 65, None)),
        "c" | "C" => Some(("c", "KeyC", 67, None)),
        "v" | "V" => Some(("v", "KeyV", 86, None)),
        "x" | "X" => Some(("x", "KeyX", 88, None)),
        "z" | "Z" => Some(("z", "KeyZ", 90, None)),
        _ => None,
    }
}

impl MobileBridge {
    #[cfg(test)]
    pub fn for_test(devtools: DevTools, primary_target: &str, primary_session: &str) -> Self {
        Self {
            devtools,
            primary_target: primary_target.to_owned(),
            primary_session: primary_session.to_owned(),
            mobile_override: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn primary_target(&self) -> &str {
        &self.primary_target
    }

    pub fn primary_session(&self) -> &str {
        &self.primary_session
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Value> {
        self.devtools.subscribe()
    }

    pub async fn enable_target_discovery(&self) -> Result<()> {
        let _ = self
            .devtools
            .call(None, "Target.setDiscoverTargets", json!({"discover": true}))
            .await?;
        Ok(())
    }

    pub async fn list_tabs(&self) -> Result<Vec<TabInfo>> {
        let result = self
            .devtools
            .call(
                None,
                "Target.getTargets",
                json!({"filter": [{"type": "page"}, {"exclude": true}]}),
            )
            .await?;
        let targets = result["targetInfos"]
            .as_array()
            .context("Chromium did not report its tabs")?;
        Ok(targets
            .iter()
            .filter(|t| {
                !t["url"]
                    .as_str()
                    .is_some_and(|url| url.starts_with("devtools://"))
            })
            .filter_map(|t| {
                let id = t["targetId"].as_str()?.to_owned();
                let url = t["url"].as_str().unwrap_or_default().to_owned();
                let title = t["title"].as_str().unwrap_or_default().to_owned();
                Some(TabInfo {
                    primary: id == self.primary_target,
                    id,
                    title,
                    url,
                })
            })
            .collect())
    }

    pub async fn attach_target(&self, target_id: &str) -> Result<String> {
        if target_id == self.primary_target {
            return Ok(self.primary_session.clone());
        }
        let attached = self
            .devtools
            .call(
                None,
                "Target.attachToTarget",
                json!({"targetId": target_id, "flatten": true}),
            )
            .await?;
        let session = attached["sessionId"]
            .as_str()
            .context("Chromium did not attach to tab")?
            .to_owned();
        let _ = self
            .devtools
            .call(Some(&session), "Page.enable", json!({}))
            .await;
        Ok(session)
    }

    pub async fn detach_target(&self, session_id: &str) {
        if session_id == self.primary_session {
            return;
        }
        let _ = self
            .devtools
            .call(
                None,
                "Target.detachFromTarget",
                json!({"sessionId": session_id}),
            )
            .await;
    }

    pub async fn activate_target(&self, target_id: &str) -> Result<()> {
        self.devtools
            .call(
                None,
                "Target.activateTarget",
                json!({"targetId": target_id}),
            )
            .await?;
        Ok(())
    }

    pub async fn close_target(&self, target_id: &str) -> Result<()> {
        ensure!(
            target_id != self.primary_target,
            "cannot close the primary tab"
        );
        self.devtools
            .call(None, "Target.closeTarget", json!({"targetId": target_id}))
            .await?;
        Ok(())
    }

    pub async fn set_viewport(
        &self,
        session: &str,
        width: u32,
        height: u32,
        dpr: f64,
    ) -> Result<(u32, u32, f64)> {
        let (w, h, scale) = clamp_mobile_viewport(width, height, dpr);
        self.mobile_override.store(true, Ordering::Release);
        self.devtools
            .call(
                Some(session),
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": w,
                    "height": h,
                    "deviceScaleFactor": scale,
                    "mobile": false,
                }),
            )
            .await?;
        Ok((w, h, scale))
    }

    pub async fn start_screencast(
        &self,
        session: &str,
        width: u32,
        height: u32,
        dpr: f64,
    ) -> Result<()> {
        let (w, h, scale) = clamp_mobile_viewport(width, height, dpr);
        let max_w = ((w as f64) * scale).round() as u32;
        let max_h = ((h as f64) * scale).round() as u32;
        self.devtools
            .call(
                Some(session),
                "Page.startScreencast",
                json!({
                    "format": "jpeg",
                    "quality": 80,
                    "maxWidth": max_w,
                    "maxHeight": max_h,
                    "everyNthFrame": 1,
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn stop_screencast(&self, session: &str) {
        let _ = self
            .devtools
            .call(Some(session), "Page.stopScreencast", json!({}))
            .await;
    }

    pub async fn ack_screencast(&self, session: &str, frame_session_id: u64) {
        let _ = self
            .devtools
            .call(
                Some(session),
                "Page.screencastFrameAck",
                json!({"sessionId": frame_session_id}),
            )
            .await;
    }

    pub async fn clear_viewport(&self, session: &str) {
        let _ = self
            .devtools
            .call(Some(session), "Page.stopScreencast", json!({}))
            .await;
        let _ = self
            .devtools
            .call(
                Some(session),
                "Emulation.clearDeviceMetricsOverride",
                json!({}),
            )
            .await;
        if session == self.primary_session {
            self.mobile_override.store(false, Ordering::Release);
        }
    }

    pub async fn tap_and_inspect(&self, session: &str, x: i32, y: i32) -> Result<FocusInfo> {
        self.devtools
            .call(
                Some(session),
                "Input.dispatchMouseEvent",
                json!({"type": "mouseMoved", "x": x, "y": y}),
            )
            .await?;
        for kind in ["mousePressed", "mouseReleased"] {
            self.devtools
                .call(
                    Some(session),
                    "Input.dispatchMouseEvent",
                    json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1}),
                )
                .await?;
        }
        self.inspect_focus(session).await
    }

    pub async fn inspect_focus(&self, session: &str) -> Result<FocusInfo> {
        let expression = format!("(function() {{ {FOCUS_INSPECT_SCRIPT} }})()");
        let result = self
            .devtools
            .call(
                Some(session),
                "Runtime.evaluate",
                json!({"expression": expression, "returnByValue": true}),
            )
            .await?;
        if result.get("exceptionDetails").is_some() {
            return Ok(FocusInfo::None);
        }
        Ok(serde_json::from_value(result["result"]["value"].clone()).unwrap_or(FocusInfo::None))
    }

    pub async fn select_options(&self, session: &str, indices: &[usize]) -> Result<bool> {
        let args = json!([indices]);
        let expression = format!("(function() {{ {SELECT_APPLY_SCRIPT} }}).apply(null, {args})");
        let result = self
            .devtools
            .call(
                Some(session),
                "Runtime.evaluate",
                json!({"expression": expression, "returnByValue": true}),
            )
            .await?;
        Ok(result["result"]["value"].as_bool().unwrap_or(false))
    }

    pub async fn wheel(&self, session: &str, x: i32, y: i32, dx: f64, dy: f64) -> Result<()> {
        let dx = if dx.is_finite() {
            dx.clamp(-2000.0, 2000.0)
        } else {
            0.0
        };
        let dy = if dy.is_finite() {
            dy.clamp(-2000.0, 2000.0)
        } else {
            0.0
        };
        self.devtools
            .call(
                Some(session),
                "Input.dispatchMouseEvent",
                json!({"type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy}),
            )
            .await?;
        Ok(())
    }

    pub async fn insert_text(&self, session: &str, text: &str) -> Result<()> {
        ensure!(text.len() <= 4096, "text input too long");
        self.devtools
            .call(Some(session), "Input.insertText", json!({"text": text}))
            .await?;
        Ok(())
    }

    pub async fn dispatch_key(
        &self,
        session: &str,
        key: &str,
        shift: bool,
        ctrl: bool,
    ) -> Result<()> {
        let Some((name, code, vk, text)) = cdp_key_spec(key) else {
            bail!("unsupported key");
        };
        let modifiers = (if ctrl { 2 } else { 0 }) | (if shift { 8 } else { 0 });
        self.devtools
            .call(
                Some(session),
                "Input.dispatchKeyEvent",
                json!({
                    "type": "rawKeyDown",
                    "key": name,
                    "code": code,
                    "windowsVirtualKeyCode": vk,
                    "modifiers": modifiers,
                }),
            )
            .await?;
        if let Some(ch) = text
            && !ctrl
        {
            self.devtools
                .call(
                    Some(session),
                    "Input.dispatchKeyEvent",
                    json!({
                        "type": "char",
                        "text": ch,
                        "unmodifiedText": ch,
                        "key": name,
                        "code": code,
                        "windowsVirtualKeyCode": vk,
                        "modifiers": modifiers,
                    }),
                )
                .await?;
        }
        self.devtools
            .call(
                Some(session),
                "Input.dispatchKeyEvent",
                json!({
                    "type": "keyUp",
                    "key": name,
                    "code": code,
                    "windowsVirtualKeyCode": vk,
                    "modifiers": modifiers,
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn navigate_history(&self, session: &str, action: &str) -> Result<()> {
        match action {
            "reload" => {
                self.devtools
                    .call(Some(session), "Page.reload", json!({}))
                    .await?;
                Ok(())
            }
            "back" | "forward" => {
                let history = self
                    .devtools
                    .call(Some(session), "Page.getNavigationHistory", json!({}))
                    .await?;
                let index = history["currentIndex"].as_i64().unwrap_or(0);
                let entries = history["entries"]
                    .as_array()
                    .context("missing navigation history")?;
                let target_index = if action == "back" {
                    index - 1
                } else {
                    index + 1
                };
                if target_index >= 0
                    && let Some(entry) = entries.get(target_index as usize)
                    && let Some(entry_id) = entry["id"].as_i64()
                {
                    self.devtools
                        .call(
                            Some(session),
                            "Page.navigateToHistoryEntry",
                            json!({"entryId": entry_id}),
                        )
                        .await?;
                }
                Ok(())
            }
            _ => bail!("unsupported navigation action"),
        }
    }

    pub async fn page_meta(&self, session: &str) -> Result<PageMeta> {
        let history = self
            .devtools
            .call(Some(session), "Page.getNavigationHistory", json!({}))
            .await?;
        let index = history["currentIndex"].as_i64().unwrap_or(0);
        let entries = history["entries"].as_array();
        let len = entries.map_or(0, Vec::len) as i64;
        let url = entries
            .and_then(|list| usize::try_from(index).ok().and_then(|i| list.get(i)))
            .and_then(|entry| entry["url"].as_str())
            .unwrap_or_default()
            .to_owned();
        Ok(PageMeta {
            url,
            can_back: index > 0,
            can_forward: index + 1 < len,
        })
    }
}

async fn page_targets(devtools: &DevTools) -> Result<Vec<String>> {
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
        let hostname = dir.join("hostname");
        tokio::fs::write(&hostname, "current-container\n").await?;

        clear_retired_container_lock(dir, &hostname).await?;
        assert!(dir.join("SingletonLock").is_symlink());
        assert!(dir.join("SingletonSocket").is_symlink());

        drop(listener);
        tokio::fs::write(&hostname, "retired-container\n").await?;
        clear_retired_container_lock(dir, &hostname).await?;
        assert!(dir.join("SingletonLock").is_symlink());

        tokio::fs::write(&hostname, "current-container\n").await?;
        clear_retired_container_lock(dir, &hostname).await?;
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

    #[test]
    fn clamps_mobile_viewport_and_maps_cdp_keys() {
        assert_eq!(clamp_mobile_viewport(100, 100, 0.5), (280, 240, 1.0));
        assert_eq!(clamp_mobile_viewport(390, 720, 2.0), (390, 720, 2.0));
        assert_eq!(clamp_mobile_viewport(2000, 1600, 3.0), (1280, 800, 2.0));
        assert_eq!(clamp_mobile_viewport(412, 680, f64::NAN), (412, 680, 1.0));
        assert_eq!(
            cdp_key_spec("Enter"),
            Some(("Enter", "Enter", 13, Some("\r")))
        );
        assert_eq!(cdp_key_spec("Tab"), Some(("Tab", "Tab", 9, None)));
        assert_eq!(
            cdp_key_spec("Backspace"),
            Some(("Backspace", "Backspace", 8, None))
        );
        assert_eq!(cdp_key_spec("Escape"), Some(("Escape", "Escape", 27, None)));
        assert_eq!(
            cdp_key_spec("ArrowLeft"),
            Some(("ArrowLeft", "ArrowLeft", 37, None))
        );
        assert_eq!(
            cdp_key_spec("ArrowUp"),
            Some(("ArrowUp", "ArrowUp", 38, None))
        );
        assert_eq!(
            cdp_key_spec("ArrowRight"),
            Some(("ArrowRight", "ArrowRight", 39, None))
        );
        assert_eq!(
            cdp_key_spec("ArrowDown"),
            Some(("ArrowDown", "ArrowDown", 40, None))
        );
        assert_eq!(cdp_key_spec("Delete"), Some(("Delete", "Delete", 46, None)));
        assert_eq!(cdp_key_spec("Home"), Some(("Home", "Home", 36, None)));
        assert_eq!(cdp_key_spec("End"), Some(("End", "End", 35, None)));
        assert_eq!(cdp_key_spec("a"), Some(("a", "KeyA", 65, None)));
        assert_eq!(cdp_key_spec("c"), Some(("c", "KeyC", 67, None)));
        assert_eq!(cdp_key_spec("v"), Some(("v", "KeyV", 86, None)));
        assert_eq!(cdp_key_spec("x"), Some(("x", "KeyX", 88, None)));
        assert_eq!(cdp_key_spec("z"), Some(("z", "KeyZ", 90, None)));
        assert_eq!(cdp_key_spec("F99"), None);
    }

    #[tokio::test]
    async fn mobile_bridge_drives_viewport_tabs_input_and_restores_desktop() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (client_stream, mut peer) = tokio::net::UnixStream::pair()?;
        let devtools = DevTools::from_stream(client_stream);
        let override_flag = Arc::new(AtomicBool::new(false));
        let bridge = MobileBridge {
            devtools,
            primary_target: "tab-1".into(),
            primary_session: "sess-1".into(),
            mobile_override: override_flag.clone(),
        };

        let peer_task = tokio::spawn(async move {
            let mut seen = Vec::new();
            let mut buf = Vec::new();
            let mut byte = [0u8; 1];
            let mut inspect_call = 0u8;
            while peer.read_exact(&mut byte).await.is_ok() {
                if byte[0] != 0 {
                    buf.push(byte[0]);
                    continue;
                }
                let req: Value = serde_json::from_slice(&buf)?;
                buf.clear();
                let id = req["id"].as_u64().unwrap();
                let method = req["method"].as_str().unwrap().to_owned();
                seen.push(method.clone());
                let result = match method.as_str() {
                    "Target.getTargets" => json!({
                        "targetInfos": [
                            {"targetId": "tab-1", "type": "page", "url": "https://shop.test/cart", "title": "Cart"},
                            {"targetId": "tab-2", "type": "page", "url": "https://pay.test/popup", "title": "Pay"},
                            {"targetId": "dt-1", "type": "page", "url": "devtools://devtools/bundled/app.html", "title": "DT"}
                        ]
                    }),
                    "Target.attachToTarget" => json!({"sessionId": "sess-2"}),
                    "Page.getNavigationHistory" => json!({
                        "currentIndex": 1,
                        "entries": [
                            {"id": 10, "url": "https://shop.test/"},
                            {"id": 11, "url": "https://shop.test/cart"},
                            {"id": 12, "url": "https://shop.test/pay"}
                        ]
                    }),
                    "Runtime.evaluate" => {
                        let expr = req["params"]["expression"].as_str().unwrap_or("");
                        if expr.contains("activeIn") && expr.contains("opt.selected = chosen") {
                            json!({"result": {"value": true}})
                        } else {
                            inspect_call += 1;
                            match inspect_call {
                                1 => json!({"result": {"value": {
                                    "kind": "input",
                                    "inputType": "email",
                                    "inputMode": "email",
                                    "autocomplete": "email",
                                    "label": "Email",
                                    "placeholder": "you@example.com",
                                    "isPassword": false,
                                    "isMultiline": false
                                }}}),
                                2 => json!({"result": {"value": {
                                    "kind": "select",
                                    "label": "Month",
                                    "multiple": false,
                                    "options": [{"index": 0, "value": "01", "label": "Jan", "disabled": false, "selected": true, "group": null}]
                                }}}),
                                3 => {
                                    json!({"result": {"value": {"kind": "iframe", "label": "Card"}}})
                                }
                                _ => json!({"exceptionDetails": {"text": "boom"}}),
                            }
                        }
                    }
                    _ => json!({}),
                };
                let reply = json!({"id": id, "result": result});
                peer.write_all(&serde_json::to_vec(&reply)?).await?;
                peer.write_all(b"\0").await?;
            }
            Ok::<_, anyhow::Error>(seen)
        });

        assert_eq!(bridge.primary_target(), "tab-1");
        assert_eq!(bridge.primary_session(), "sess-1");
        let _rx = bridge.subscribe();
        bridge.enable_target_discovery().await?;
        let tabs = bridge.list_tabs().await?;
        assert_eq!(tabs.len(), 2);
        assert!(tabs[0].primary && !tabs[1].primary);
        assert_eq!(bridge.attach_target("tab-1").await?, "sess-1");
        assert_eq!(bridge.attach_target("tab-2").await?, "sess-2");
        bridge.activate_target("tab-2").await?;
        assert!(bridge.close_target("tab-1").await.is_err());
        bridge.close_target("tab-2").await?;
        bridge.detach_target("sess-1").await;
        bridge.detach_target("sess-2").await;

        assert_eq!(
            bridge.set_viewport("sess-1", 412, 915, 2.0).await?,
            (412, 800, 2.0)
        );
        assert!(override_flag.load(Ordering::Acquire));
        bridge.start_screencast("sess-1", 412, 800, 2.0).await?;
        bridge.ack_screencast("sess-1", 3).await;
        bridge.stop_screencast("sess-1").await;

        assert!(matches!(
            bridge.tap_and_inspect("sess-1", 20, 30).await?,
            FocusInfo::Input { .. }
        ));
        assert!(matches!(
            bridge.inspect_focus("sess-1").await?,
            FocusInfo::Select { .. }
        ));
        assert!(matches!(
            bridge.inspect_focus("sess-1").await?,
            FocusInfo::Iframe { .. }
        ));
        assert_eq!(bridge.inspect_focus("sess-1").await?, FocusInfo::None);
        assert!(bridge.select_options("sess-1", &[0]).await?);

        bridge.wheel("sess-1", 10, 20, f64::NAN, 5000.0).await?;
        bridge.wheel("sess-1", 10, 20, 12.0, f64::NAN).await?;
        bridge.insert_text("sess-1", "4242").await?;
        assert!(
            bridge
                .insert_text("sess-1", &"a".repeat(4097))
                .await
                .is_err()
        );
        bridge.dispatch_key("sess-1", "Enter", false, false).await?;
        bridge.dispatch_key("sess-1", "Tab", true, false).await?;
        bridge.dispatch_key("sess-1", "a", false, true).await?;
        assert!(
            bridge
                .dispatch_key("sess-1", "Nope", false, false)
                .await
                .is_err()
        );

        let meta = bridge.page_meta("sess-1").await?;
        assert_eq!(meta.url, "https://shop.test/cart");
        assert!(meta.can_back && meta.can_forward);
        bridge.navigate_history("sess-1", "back").await?;
        bridge.navigate_history("sess-1", "forward").await?;
        bridge.navigate_history("sess-1", "reload").await?;
        assert!(bridge.navigate_history("sess-1", "nope").await.is_err());

        bridge.clear_viewport("sess-2").await;
        assert!(override_flag.load(Ordering::Acquire));
        bridge.clear_viewport("sess-1").await;
        assert!(!override_flag.load(Ordering::Acquire));

        drop(bridge);
        let seen = peer_task.await??;
        assert!(seen.contains(&"Emulation.setDeviceMetricsOverride".to_owned()));
        assert!(seen.contains(&"Emulation.clearDeviceMetricsOverride".to_owned()));
        assert!(seen.contains(&"Page.startScreencast".to_owned()));
        assert!(seen.contains(&"Page.stopScreencast".to_owned()));
        Ok(())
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
