use crate::desktop::Display;
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Client, Method};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    path::Path,
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tokio::{
    net::TcpListener,
    process::{Child, Command},
    time::sleep,
};

pub struct Browser {
    healthy: AtomicBool,
    child: Child,
    client: Client,
    endpoint: String,
    debugger: Option<(SocketAddr, tempfile::TempDir)>,
    pub display: Display,
}

#[derive(Deserialize)]
pub struct Page {
    pub url: String,
    pub challenge: bool,
    pub ready: bool,
}

const PAGE_STATE: &str = r#"
    const visible = e => !!e && e.getClientRects().length > 0;
    const challenge = [...document.querySelectorAll('input[type=password],input[autocomplete=one-time-code],iframe[src^="https://challenges.cloudflare.com/"]')].some(visible)
        || !!document.querySelector('script[src^="/cdn-cgi/challenge-platform/"]');
    return {url: document.documentURI.startsWith('chrome-error:') ? document.documentURI : location.href,
            challenge, ready: !arguments[0] || visible(document.querySelector(arguments[0]))};
"#;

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
        let display = Display::start().await?;
        let socket = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = socket.local_addr()?.port();
        drop(socket);
        let mut child = Command::new(
            std::env::var_os("SESSIONS_CHROMEDRIVER").unwrap_or_else(|| "chromedriver".into()),
        )
        .env_remove("SESSIONS_ADMIN_TOKEN")
        .env_remove("SESSIONS_AGENTS_FILE")
        .env_remove("SESSIONS_GATEWAY_KEY")
        .env_remove("SESSIONS_NOTIFICATION_WEBHOOK")
        .env("DISPLAY", &display.name)
        .env("XAUTHORITY", &display.authority)
        .arg(format!("--port={port}"))
        .arg("--allowed-ips=127.0.0.1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("start chromedriver")?;
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(25))
            .build()?;
        let endpoint = format!("http://127.0.0.1:{port}");
        let started = Instant::now();
        loop {
            if child.try_wait()?.is_some() {
                bail!("chromedriver exited during startup")
            }
            if client
                .get(format!("{endpoint}/status"))
                .send()
                .await
                .is_ok()
            {
                break;
            }
            if started.elapsed() > Duration::from_secs(8) {
                bail!("chromedriver failed to start")
            }
            sleep(Duration::from_millis(60)).await;
        }
        let args = vec![
            if programmatic {
                "--remote-debugging-port=0"
            } else {
                "--remote-debugging-pipe"
            }
            .to_owned(),
            "--ozone-platform=x11".into(),
            "--window-position=0,0".into(),
            "--window-size=1280,800".into(),
            "--force-device-scale-factor=1".into(),
            "--no-first-run".into(),
            "--restore-last-session".into(),
            "--disable-sync".into(),
            "--disable-extensions".into(),
            "--disable-background-networking".into(),
            "--disable-dev-shm-usage".into(),
            "--disable-quic".into(),
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into(),
            "--proxy-bypass-list=<-loopback>".into(),
            format!("--proxy-server=http://{proxy}"),
            format!("--user-data-dir={}", profile.display()),
        ];
        let mut options = json!({"args":args,"prefs":{"credentials_enable_service":false,"profile.password_manager_enabled":false,
            "profile.default_content_setting_values.notifications":2,"download_restrictions":3}});
        if let Some(binary) = std::env::var_os("SESSIONS_CHROMIUM") {
            options["binary"] = binary.to_string_lossy().as_ref().into();
        }
        let reply: Value = client
            .post(format!("{endpoint}/session"))
            .json(&json!({"capabilities":{"alwaysMatch":{
                "browserName":"chrome","goog:chromeOptions":options,"pageLoadStrategy":"eager",
                "timeouts":{"script":4000,"pageLoad":18000,"implicit":0}
            }}}))
            .send()
            .await?
            .json()
            .await?;
        let id = reply
            .pointer("/value/sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                anyhow!("Chromium could not start with its configured profile and sandbox")
            })?;
        let debugger = if programmatic {
            let endpoint = reply
                .pointer("/value/capabilities/goog:chromeOptions/debuggerAddress")
                .and_then(Value::as_str)
                .context("Chromium has no debugging endpoint")?;
            let address: SocketAddr = if let Some(port) = endpoint.strip_prefix("localhost:") {
                SocketAddr::from(([127, 0, 0, 1], port.parse::<u16>()?))
            } else {
                endpoint.parse()?
            };
            anyhow::ensure!(address.ip().is_loopback(), "invalid debugging endpoint");
            Some((address, tempfile::Builder::new().prefix("ab-").tempdir()?))
        } else {
            None
        };
        Ok(Self {
            healthy: AtomicBool::new(true),
            child,
            client,
            endpoint: format!("{endpoint}/session/{id}"),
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
        let tabs = self
            .cmd(Method::GET, "/window/handles", Value::Null)
            .await?;
        Ok(tabs.as_array().is_some_and(|tabs| tabs.len() == 1))
    }
    pub fn alive(&mut self) -> bool {
        self.healthy.load(Ordering::Relaxed)
            && matches!(self.child.try_wait(), Ok(None))
            && self.display.alive()
    }
    pub async fn close(mut self) {
        let _ = self.client.delete(&self.endpoint).send().await;
        let _ = self.child.kill().await;
        self.display.close().await;
    }
    async fn cmd(&self, method: Method, path: &str, params: Value) -> Result<Value> {
        let mut req = self
            .client
            .request(method.clone(), format!("{}{path}", self.endpoint));
        if method == Method::POST {
            req = req.json(&params);
        }
        let res = req
            .send()
            .await
            .inspect_err(|_| self.healthy.store(false, Ordering::Relaxed))?;
        let status = res.status();
        let data = res.json::<Value>().await?;
        if !status.is_success() {
            let error = data
                .pointer("/value/error")
                .and_then(Value::as_str)
                .unwrap_or("driver error");
            if matches!(
                error,
                "invalid session id" | "no such window" | "disconnected"
            ) {
                self.healthy.store(false, Ordering::Relaxed);
            }
            bail!("browser operation failed: {error}")
        }
        Ok(data["value"].clone())
    }
    async fn script(&self, script: &str, args: Value) -> Result<Value> {
        self.cmd(
            Method::POST,
            "/execute/sync",
            json!({"script":script,"args":args}),
        )
        .await
    }
    pub async fn navigate(&self, url: &str) -> Result<()> {
        self.cmd(Method::POST, "/url", json!({"url":url})).await?;
        Ok(())
    }
    pub async fn page(&self, ready: &str) -> Result<Page> {
        let state = self.script(PAGE_STATE, json!([ready])).await?;
        Ok(serde_json::from_value(state)?)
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
    async fn element(&self, selector: &str) -> Result<String> {
        let element = self
            .cmd(
                Method::POST,
                "/element",
                json!({"using":"css selector","value":selector}),
            )
            .await?;
        element["element-6066-11e4-a52e-4f735466cecf"]
            .as_str()
            .map(str::to_owned)
            .context("element unavailable")
    }
    pub async fn click(&self, selector: &str) -> Result<()> {
        let el = self.element(selector).await?;
        self.cmd(Method::POST, &format!("/element/{el}/click"), json!({}))
            .await?;
        Ok(())
    }
    pub async fn fill(&self, selector: &str, text: &str, origin: &str) -> Result<()> {
        // WebDriver's element send-keys interprets file inputs as local file paths.
        // Restrict fills to ordinary text controls in the approved document.
        let result = self
            .script(
                r#"
          if (location.origin !== arguments[2]) return false;
          const el = document.querySelector(arguments[0]);
          const isTextInput = el instanceof HTMLInputElement &&
            ["text","search","tel","url","email","number"].includes(el.type);
          if ((!isTextInput && !(el instanceof HTMLTextAreaElement)) ||
              el.readOnly || el.disabled || !el.getClientRects().length) return false;
          const proto = isTextInput ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
          Object.getOwnPropertyDescriptor(proto, "value").set.call(el, arguments[1]);
          el.dispatchEvent(new Event("input", {bubbles:true}));
          el.dispatchEvent(new Event("change", {bubbles:true}));
          return true;
        "#,
                json!([selector, text, origin]),
            )
            .await?;
        anyhow::ensure!(
            result == true,
            "expected an editable text field on the approved site"
        );
        Ok(())
    }
    pub async fn pointer(&self, x: i32, y: i32) -> Result<()> {
        self.cmd(Method::POST,"/actions",json!({"actions":[{"type":"pointer","id":"mouse","parameters":{"pointerType":"mouse"},
            "actions":[{"type":"pointerMove","x":x,"y":y,"origin":"viewport"},{"type":"pointerDown","button":0},{"type":"pointerUp","button":0}]}]})).await?;
        Ok(())
    }
    pub async fn text(&self, text: &str) -> Result<()> {
        self.cmd(
            Method::POST,
            "/goog/cdp/execute",
            json!({"cmd":"Input.insertText","params":{"text":text}}),
        )
        .await?;
        Ok(())
    }
    pub async fn key(&self, key: &str) -> Result<()> {
        let code = match key {
            "Enter" => "\u{e007}",
            "Tab" => "\u{e004}",
            "Backspace" => "\u{e003}",
            "Escape" => "\u{e00c}",
            "ArrowLeft" => "\u{e012}",
            "ArrowUp" => "\u{e013}",
            "ArrowRight" => "\u{e014}",
            "ArrowDown" => "\u{e015}",
            "Delete" => "\u{e017}",
            _ => bail!("unsupported key"),
        };
        self.cmd(Method::POST,"/actions",json!({"actions":[{"type":"key","id":"keyboard","actions":[{"type":"keyDown","value":code},{"type":"keyUp","value":code}]}]})).await?;
        Ok(())
    }
    pub async fn scroll(&self, x: i32, y: i32) -> Result<()> {
        self.script("window.scrollBy(arguments[0],arguments[1]);", json!([x, y]))
            .await?;
        Ok(())
    }
    pub async fn screenshot(&self, thumbnail: bool) -> Result<Vec<u8>> {
        let raw = if thumbnail {
            let bounds=self.script("return {x:scrollX,y:scrollY,width:innerWidth,height:innerHeight,scale:Math.min(1,360/innerWidth)};",json!([])).await?;
            self.cmd(Method::POST,"/goog/cdp/execute",json!({"cmd":"Page.captureScreenshot","params":{"format":"png","clip":bounds,"captureBeyondViewport":false}})).await?["data"].clone()
        } else {
            self.cmd(Method::GET, "/screenshot", Value::Null).await?
        };
        Ok(STANDARD.decode(raw.as_str().context("browser frame unavailable")?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires the packaged Chromium, TigerVNC, agent-browser and Xvfb"]
    async fn visual_and_programmatic_input_share_a_browser() -> Result<()> {
        let profile = tempfile::tempdir()?;
        let browser = Browser::launch_profile(profile.path(), "127.0.0.1:9".parse()?, true).await?;
        let result = async {
            browser.navigate("data:text/html,<input autofocus aria-label=Memo><button onclick=\"document.title='Clicked'\">Apply</button>").await?;
            browser.visual(crate::visual::VisualAction::Type { text: "hello".into() }).await?;
            let value = browser.script("return document.querySelector('input').value", json!([])).await?;
            assert_eq!(value, "hello");
            let lease = uuid::Uuid::new_v4().to_string();
            let reply = browser.agent_browser(&lease, crate::programmatic::Action::Snapshot).await?;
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
