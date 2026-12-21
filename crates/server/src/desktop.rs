use crate::{
    access::{Error, Result, fail},
    session::WATCH_TTL,
    store::Shared,
};
use anyhow::{Context, ensure};
use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, Version, header},
    response::Response,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use hyper_util::rt::TokioIo;
use rustix::process::{Pid, Signal, kill_process};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
    process::{Child, Command},
    sync::{oneshot, watch},
    task::JoinHandle,
    time::{sleep, sleep_until, timeout},
};
use uuid::Uuid;

const COOKIE: &str = "sessions_desktop";
const WATCH_COOKIE: &str = "sessions_watch";
const STARTUP: Duration = Duration::from_secs(5);

/// Chromium keeps this display for its whole lifetime. The broker gates Selkies
/// access with either a private control lease or a read-only watch ticket.
pub struct Display {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
    pub name: String,
    pub authority: PathBuf,
}

impl Display {
    pub async fn start() -> anyhow::Result<Self> {
        let directory = tempfile::Builder::new().prefix("sessions-x11-").tempdir()?;
        let authority = directory.path().join("authority");
        let cookie = Uuid::new_v4().simple().to_string();
        authorize_display(&authority, ":0", &cookie).await?;
        let mut child = Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1280x800x24",
                "-nolisten",
                "tcp",
                "-noreset",
                "-auth",
            ])
            .arg(&authority)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("start private X display")?;
        let mut number = String::new();
        let ready = timeout(
            STARTUP,
            BufReader::new(child.stdout.take().context("missing X display pipe")?)
                .read_line(&mut number),
        )
        .await;
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(async move {
            let _directory = directory;
            tokio::select! {
                _ = child.wait() => {}
                _ = stopped => {
                    if let Some(pid) = child.id().and_then(|pid| Pid::from_raw(pid as i32)) {
                        let _ = kill_process(pid, Signal::TERM);
                    }
                    if timeout(Duration::from_secs(2), child.wait()).await.is_err() {
                        let _ = child.kill().await;
                    }
                }
            }
        });
        ready??;
        let number: u16 = number
            .trim()
            .parse()
            .context("allocate private X display")?;
        let name = format!(":{number}");
        if name != ":0" {
            authorize_display(&authority, &name, &cookie).await?;
        }
        Ok(Self {
            stop,
            task,
            name,
            authority,
        })
    }

    pub fn alive(&self) -> bool {
        !self.task.is_finished()
    }

    pub async fn close(self) {
        let _ = self.stop.send(());
        let _ = self.task.await;
    }
}

async fn authorize_display(path: &Path, name: &str, cookie: &str) -> anyhow::Result<()> {
    let mut command = Command::new("xauth")
        .args(["-q", "-f"])
        .arg(path)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = command.stdin.take().context("missing xauth input")?;
    input
        .write_all(format!("add {name} . {cookie}\n").as_bytes())
        .await?;
    drop(input);
    ensure!(
        timeout(STARTUP, command.wait()).await??.success(),
        "authorize private X display"
    );
    Ok(())
}

pub struct Desktop {
    child: Child,
    socket: PathBuf,
    auth: Option<HeaderValue>,
    _directory: TempDir,
}

impl Desktop {
    fn start(display: &Display, id: &str) -> anyhow::Result<Self> {
        Self::spawn(display, id, false)
    }

    fn start_watch(display: &Display, id: &str) -> anyhow::Result<Self> {
        Self::spawn(display, id, true)
    }

    fn spawn(display: &Display, id: &str, read_only: bool) -> anyhow::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix(if read_only {
                "sessions-watch-"
            } else {
                "sessions-view-"
            })
            .tempdir()?;
        let socket = directory.path().join("stream");
        let binary = std::env::var_os("SESSIONS_SELKIES").unwrap_or_else(|| "selkies".into());
        let mut command = Command::new(binary);
        command
            // An explicit server argument attaches to the existing display.
            .arg("--enable-https=false")
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", directory.path())
            .env("DISPLAY", &display.name)
            .env("XAUTHORITY", &display.authority)
            .env("SELKIES_UNIX_SOCKET", &socket)
            .env(
                "SELKIES_SUBFOLDER",
                if read_only {
                    format!("/watch/{id}")
                } else {
                    format!("/desktop/{id}")
                },
            )
            .env("SELKIES_MODE", "websockets")
            .env("SELKIES_ENABLE_DUAL_MODE", "false")
            .env("SELKIES_ENCODER", "jpeg")
            .env("SELKIES_FRAMERATE", if read_only { "15" } else { "30" })
            .env("SELKIES_MANUAL_WIDTH", "1280")
            .env("SELKIES_MANUAL_HEIGHT", "800")
            .env("SELKIES_AUDIO_ENABLED", "false|locked")
            .env("SELKIES_MICROPHONE_ENABLED", "false|locked")
            .env("SELKIES_WEBCAM_ENABLED", "false|locked")
            .env("SELKIES_GAMEPAD_ENABLED", "false|locked")
            .env("SELKIES_SECOND_SCREEN", "false|locked")
            .env("SELKIES_ENABLE_SHARING", "false")
            .env("SELKIES_COMMAND_ENABLED", "false")
            .env("SELKIES_FILE_TRANSFERS", "none")
            .env("SELKIES_PRINTING_ENABLED", "false")
            .env("SELKIES_UI_LAYOUT", "wish")
            .env("SELKIES_UI_SHOW_LOGO", "false")
            .env("SELKIES_UI_SHOW_CORE_BUTTONS", "false")
            .env("SELKIES_UI_SIDEBAR_SHOW_APPS", "false")
            .env("SELKIES_UI_SIDEBAR_SHOW_FILES", "false")
            .env("SELKIES_UI_SIDEBAR_SHOW_SHARING", "false")
            .env("SELKIES_UI_SIDEBAR_SHOW_AUDIO_SETTINGS", "false")
            .env("SELKIES_UI_SIDEBAR_SHOW_GAMEPADS", "false")
            .env("SELKIES_UI_SIDEBAR_SHOW_WEBCAM", "false")
            .env("SELKIES_UI_SIDEBAR_SHOW_GAMING_MODE", "false")
            .env("SELKIES_UI_SIDEBAR_SHOW_SOFT_BUTTONS", "false")
            .env("SELKIES_UI_SIDEBAR_SHOW_STATS", "false");
        let auth = if read_only {
            let control_password = Uuid::new_v4().simple().to_string();
            let view_password = Uuid::new_v4().simple().to_string();
            command
                .env("SELKIES_ENABLE_BASIC_AUTH", "true")
                .env("SELKIES_BASIC_AUTH_USER", "viewer")
                .env("SELKIES_BASIC_AUTH_PASSWORD", &control_password)
                .env("SELKIES_BASIC_AUTH_VIEWONLY_PASSWORD", &view_password)
                .env("SELKIES_ENABLE_CLIPBOARD", "false")
                .env("SELKIES_UI_SIDEBAR_SHOW_CLIPBOARD", "false")
                .env("SELKIES_UI_SIDEBAR_SHOW_SHORTCUTS", "false")
                .env("SELKIES_UI_SIDEBAR_SHOW_TRACKPAD", "false")
                .env("SELKIES_UI_SIDEBAR_SHOW_KEYBOARD_BUTTON", "false");
            let encoded = STANDARD.encode(format!("viewer:{view_password}"));
            let mut value = HeaderValue::from_str(&format!("Basic {encoded}"))?;
            value.set_sensitive(true);
            Some(value)
        } else {
            command
                // The private socket is reachable only through the lease-authenticated proxy.
                .env("SELKIES_ENABLE_BASIC_AUTH", "false")
                .env("SELKIES_ENABLE_CLIPBOARD", "in");
            None
        };
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("start Selkies viewer")?;
        Ok(Self {
            child,
            socket,
            auth,
            _directory: directory,
        })
    }

    pub async fn stop(&mut self) {
        let _ = self.child.kill().await;
    }

    async fn connect(&mut self) -> anyhow::Result<UnixStream> {
        timeout(STARTUP, async {
            loop {
                ensure!(self.child.try_wait()?.is_none(), "Selkies stopped");
                if let Ok(stream) = UnixStream::connect(&self.socket).await {
                    return Ok(stream);
                }
                sleep(Duration::from_millis(40)).await;
            }
        })
        .await?
    }
}

pub fn cookie(id: &str, lease: &str) -> Result<HeaderValue> {
    HeaderValue::from_str(&format!(
        "{COOKIE}={lease}; Max-Age=1800; Path=/desktop/{id}/; HttpOnly; Secure; SameSite=Strict"
    ))
    .map_err(|_| fail())
}

pub fn watch_cookie(id: &str, ticket: &str) -> Result<HeaderValue> {
    HeaderValue::from_str(&format!(
        "{WATCH_COOKIE}={ticket}; Max-Age={}; Path=/watch/{id}/; HttpOnly; Secure; SameSite=Strict",
        WATCH_TTL.as_secs()
    ))
    .map_err(|_| fail())
}

pub fn watch_credential(headers: &HeaderMap) -> Option<&str> {
    cookie_value(headers, WATCH_COOKIE)
}

pub(crate) fn credential(headers: &HeaderMap) -> Option<&str> {
    cookie_value(headers, COOKIE)
}

fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))
}

fn allowed_asset(asset: &str, websocket: bool) -> bool {
    if websocket {
        return asset == "api/websockets";
    }
    matches!(
        asset,
        "" | "index.html"
            | "api/status"
            | "selkies-core.js"
            | "icon.png"
            | "icon-512.png"
            | "favicon.ico"
            | "manifest.json"
            | "selkies.svg"
    ) || asset.strip_prefix("assets/").is_some_and(|name| {
        !name.is_empty()
            && !name.contains("..")
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_./".contains(&c))
    })
}

pub async fn viewer(State(st): State<Shared>, request: Request) -> Result<Response> {
    let denied = || Error::new(StatusCode::NOT_FOUND, "private viewer unavailable");
    let (id, asset) = request
        .uri()
        .path()
        .strip_prefix("/desktop/")
        .and_then(|path| path.split_once('/'))
        .ok_or_else(denied)?;
    let websocket = is_websocket(&request);
    if !allowed_asset(asset, websocket) {
        return Err(denied());
    }
    let key = credential(request.headers()).ok_or_else(denied)?;
    let handle = st
        .sessions
        .read()
        .await
        .get(id)
        .map(|entry| entry.session.clone())
        .ok_or_else(denied)?;
    let stream = {
        let mut session = handle.lock().await;
        session.expire();
        let session = &mut *session;
        let lease = session
            .lease
            .as_mut()
            .filter(|lease| lease.human && bool::from(lease.id.as_bytes().ct_eq(key.as_bytes())))
            .ok_or_else(denied)?;
        if let Some(event) = request.extensions().get::<crate::audit::EventContext>() {
            event.actor(&lease.user, true);
        }
        let browser = session.browser.as_ref().ok_or_else(fail)?;
        browser.ensure_desktop_viewport().await;
        if lease.desktop.is_none() {
            lease.desktop = Some(Desktop::start(&browser.display, id)?);
        }
        let desktop = lease.desktop.as_mut().ok_or_else(fail)?;
        match desktop.connect().await {
            Ok(stream) => stream,
            Err(error) => {
                lease.desktop = None;
                return Err(error.into());
            }
        }
    };
    proxy_stream(request, stream, None, None, websocket, denied).await
}

pub async fn watch_viewer(State(st): State<Shared>, request: Request) -> Result<Response> {
    let denied = || Error::new(StatusCode::NOT_FOUND, "watch viewer unavailable");
    let (id, asset) = request
        .uri()
        .path()
        .strip_prefix("/watch/")
        .and_then(|path| path.split_once('/'))
        .ok_or_else(denied)?;
    let websocket = is_websocket(&request);
    if !allowed_asset(asset, websocket) {
        return Err(denied());
    }
    let key = watch_credential(request.headers()).ok_or_else(denied)?;
    let handle = st
        .sessions
        .read()
        .await
        .get(id)
        .map(|entry| entry.session.clone())
        .ok_or_else(denied)?;
    let (stream, auth, validity) = {
        let mut session = handle.lock().await;
        session.expire();
        session.prune_watch_tickets();
        if session.lease.as_ref().is_some_and(|l| l.human) {
            return Err(denied());
        }
        let (operator, user, validity) = session.authorize_watch_ticket(key).ok_or_else(denied)?;
        if let Some(event) = request.extensions().get::<crate::audit::EventContext>() {
            event.actor(user, operator);
        }
        if session.record.needs_sign_in && !operator {
            return Err(denied());
        }
        let browser = session.browser.as_ref().ok_or_else(denied)?;
        if session.watch_desktop.is_none() {
            session.watch_desktop = Some(Desktop::start_watch(&browser.display, id)?);
        }
        let desktop = session.watch_desktop.as_mut().ok_or_else(fail)?;
        let auth = desktop.auth.clone();
        match desktop.connect().await {
            Ok(stream) => (stream, auth, validity),
            Err(error) => {
                session.watch_desktop = None;
                return Err(error.into());
            }
        }
    };
    proxy_stream(request, stream, auth, Some(validity), websocket, denied).await
}

async fn watch_ended(mut validity: watch::Receiver<Instant>) {
    loop {
        let until = *validity.borrow_and_update();
        tokio::select! {
            _ = sleep_until(until.into()) => return,
            changed = validity.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
    }
}

fn is_websocket(request: &Request) -> bool {
    request
        .headers()
        .get(header::UPGRADE)
        .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"websocket"))
}

async fn proxy_stream(
    mut request: Request,
    stream: UnixStream,
    auth: Option<HeaderValue>,
    validity: Option<watch::Receiver<Instant>>,
    websocket: bool,
    denied: impl Fn() -> Error,
) -> Result<Response> {
    let upgrade = websocket.then(|| hyper::upgrade::on(&mut request));
    let mut forward = Request::new(Body::empty());
    *forward.version_mut() = Version::HTTP_11;
    *forward.method_mut() = request.method().clone();
    *forward.uri_mut() = request
        .uri()
        .path_and_query()
        .ok_or_else(&denied)?
        .as_str()
        .parse()
        .map_err(|_| denied())?;
    for header in [
        header::HOST,
        header::ORIGIN,
        header::ACCEPT_ENCODING,
        header::SEC_WEBSOCKET_KEY,
        header::SEC_WEBSOCKET_VERSION,
        header::SEC_WEBSOCKET_PROTOCOL,
        header::HeaderName::from_static("sec-fetch-site"),
        header::HeaderName::from_static("x-forwarded-proto"),
    ] {
        for value in request.headers().get_all(&header) {
            forward.headers_mut().append(&header, value.clone());
        }
    }
    if let Some(auth) = auth {
        forward.headers_mut().insert(header::AUTHORIZATION, auth);
    }
    if !forward.headers().contains_key(header::HOST)
        && let Some(authority) = request.uri().authority()
        && let Ok(host) = HeaderValue::from_str(authority.as_str())
    {
        forward.headers_mut().insert(header::HOST, host);
    }
    if websocket {
        forward
            .headers_mut()
            .insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        forward
            .headers_mut()
            .insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    } else {
        forward
            .headers_mut()
            .insert(header::CONNECTION, HeaderValue::from_static("close"));
    }

    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|_| fail())?;
    tokio::spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    let mut response = timeout(STARTUP, sender.send_request(forward))
        .await
        .map_err(|_| fail())?
        .map_err(|_| fail())?;
    if response.status() == StatusCode::SWITCHING_PROTOCOLS
        && let Some(client) = upgrade
    {
        let server = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            if let Ok((client, server)) = tokio::try_join!(client, server) {
                let mut client = TokioIo::new(client);
                let mut server = TokioIo::new(server);
                let copy = tokio::io::copy_bidirectional(&mut client, &mut server);
                if let Some(validity) = validity {
                    tokio::select! { biased; _ = watch_ended(validity) => {}, _ = copy => {} }
                } else {
                    let _ = copy.await;
                }
            }
        });
    }
    response.headers_mut().remove(header::SET_COOKIE);
    Ok(response.map(Body::new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_accepts_only_streaming_and_client_assets() {
        assert!(allowed_asset("", false));
        assert!(allowed_asset("api/status", false));
        assert!(allowed_asset("api/websockets", true));
        assert!(!allowed_asset("api/websockets", false));
        assert!(!allowed_asset("api/status", true));
        assert!(!allowed_asset("api/tokens", false));
        assert!(!allowed_asset("assets/../api/tokens", false));
        assert!(!allowed_asset("assets/%2e%2e/api/tokens", false));
    }

    #[test]
    fn desktop_cookie_is_path_scoped_and_does_not_match_other_credentials() {
        let value = cookie("orders", "test-key").unwrap();
        assert_eq!(
            value,
            "sessions_desktop=test-key; Max-Age=1800; Path=/desktop/orders/; HttpOnly; Secure; SameSite=Strict"
        );
        let mut headers = HeaderMap::new();
        headers.append(header::COOKIE, HeaderValue::from_static("another=test-key"));
        assert_eq!(credential(&headers), None);
        headers.append(
            header::COOKIE,
            HeaderValue::from_static("one=two; sessions_desktop=test-key"),
        );
        assert_eq!(credential(&headers), Some("test-key"));
        let watch = watch_cookie("orders", "watch-key").unwrap();
        assert_eq!(
            watch,
            "sessions_watch=watch-key; Max-Age=90; Path=/watch/orders/; HttpOnly; Secure; SameSite=Strict"
        );
        headers.append(
            header::COOKIE,
            HeaderValue::from_static("sessions_watch=watch-key"),
        );
        assert_eq!(watch_credential(&headers), Some("watch-key"));
    }
}
