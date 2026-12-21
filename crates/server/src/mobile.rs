use crate::{
    access::{Error, Result, fail},
    browser::{FocusInfo, MobileBridge, PageMeta, TabInfo},
    desktop,
    store::Shared,
};
use axum::{
    Extension,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{HeaderMap, StatusCode},
    response::Response,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use subtle::ConstantTimeEq;
use tokio::sync::{broadcast, watch};

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum ClientMessage {
    Resize {
        width: u32,
        height: u32,
        #[serde(default = "default_dpr")]
        dpr: f64,
    },
    Tap {
        x: i32,
        y: i32,
    },
    Scroll {
        x: i32,
        y: i32,
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
    },
    Text {
        text: String,
    },
    Key {
        key: String,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        ctrl: bool,
    },
    Select {
        indices: Vec<usize>,
    },
    Nav {
        action: String,
    },
    Tab {
        action: String,
        id: String,
    },
}

fn default_dpr() -> f64 {
    1.0
}

#[derive(Serialize)]
struct TabView {
    id: String,
    title: String,
    url: String,
    primary: bool,
    active: bool,
}

pub async fn viewer(
    State(st): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    event: Option<Extension<crate::audit::EventContext>>,
    ws: std::result::Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response> {
    let denied = || Error::new(StatusCode::NOT_FOUND, "mobile viewer unavailable");
    let key = desktop::credential(&headers).ok_or_else(denied)?;
    let ws = ws.map_err(|_| denied())?;
    let handle = st
        .sessions
        .read()
        .await
        .get(&id)
        .map(|entry| entry.session.clone())
        .ok_or_else(denied)?;
    let (bridge, lease_rx, generation) = {
        let mut session = handle.lock().await;
        session.expire();
        let session = &mut *session;
        let lease = session
            .lease
            .as_mut()
            .filter(|lease| lease.human && bool::from(lease.id.as_bytes().ct_eq(key.as_bytes())))
            .ok_or_else(denied)?;
        if let Some(Extension(ctx)) = event {
            ctx.actor(&lease.user, true);
        }
        let browser = session.browser.as_ref().ok_or_else(fail)?;
        let (generation, lease_rx) = lease.claim_mobile();
        (browser.mobile_bridge(), lease_rx, generation)
    };
    Ok(ws
        .max_message_size(64 * 1024)
        .on_upgrade(move |socket| serve(socket, bridge, lease_rx, generation)))
}

async fn lease_ended(rx: &mut watch::Receiver<u64>, expected: u64) -> bool {
    loop {
        if *rx.borrow_and_update() != expected {
            return true;
        }
        if rx.changed().await.is_err() {
            return false;
        }
    }
}

struct StreamState {
    bridge: MobileBridge,
    active_target: String,
    active_session: String,
    extra_sessions: HashMap<String, String>,
    viewport: Option<(u32, u32, f64)>,
}

impl StreamState {
    fn new(bridge: MobileBridge) -> Self {
        let active_target = bridge.primary_target().to_owned();
        let active_session = bridge.primary_session().to_owned();
        Self {
            bridge,
            active_target,
            active_session,
            extra_sessions: HashMap::new(),
            viewport: None,
        }
    }

    async fn apply_viewport(&mut self, width: u32, height: u32, dpr: f64) -> anyhow::Result<()> {
        let realized = self
            .bridge
            .set_viewport(&self.active_session, width, height, dpr)
            .await?;
        self.viewport = Some(realized);
        self.bridge.stop_screencast(&self.active_session).await;
        self.bridge
            .start_screencast(&self.active_session, realized.0, realized.1, realized.2)
            .await?;
        Ok(())
    }

    async fn switch_target(&mut self, target_id: &str) -> anyhow::Result<()> {
        if target_id == self.active_target {
            return Ok(());
        }
        let next_session = if target_id == self.bridge.primary_target() {
            self.bridge.primary_session().to_owned()
        } else if let Some(existing) = self.extra_sessions.get(target_id) {
            existing.clone()
        } else {
            let attached = self.bridge.attach_target(target_id).await?;
            self.extra_sessions
                .insert(target_id.to_owned(), attached.clone());
            attached
        };
        self.bridge.stop_screencast(&self.active_session).await;
        let _ = self.bridge.activate_target(target_id).await;
        self.active_target = target_id.to_owned();
        self.active_session = next_session;
        if let Some((w, h, scale)) = self.viewport {
            self.apply_viewport(w, h, scale).await?;
        }
        Ok(())
    }

    async fn meta_payload(&self) -> Value {
        let meta = self
            .bridge
            .page_meta(&self.active_session)
            .await
            .unwrap_or(PageMeta {
                url: String::new(),
                can_back: false,
                can_forward: false,
            });
        let tabs: Vec<TabView> = self
            .bridge
            .list_tabs()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|tab: TabInfo| TabView {
                active: tab.id == self.active_target,
                id: tab.id,
                title: tab.title,
                url: tab.url,
                primary: tab.primary,
            })
            .collect();
        let (width, height) = self.viewport.map_or((0, 0), |(w, h, _)| (w, h));
        json!({
            "type": "meta",
            "width": width,
            "height": height,
            "url": meta.url,
            "canBack": meta.can_back,
            "canForward": meta.can_forward,
            "tabs": tabs,
        })
    }

    async fn cleanup(&mut self, superseded: bool) {
        let extras: Vec<String> = self.extra_sessions.drain().map(|(_, s)| s).collect();
        for session in extras {
            self.bridge.clear_viewport(&session).await;
            self.bridge.detach_target(&session).await;
        }
        if !superseded {
            self.bridge
                .clear_viewport(self.bridge.primary_session())
                .await;
        }
    }
}

async fn send_json(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    value: &Value,
) -> bool {
    sink.send(Message::Text(value.to_string().into()))
        .await
        .is_ok()
}

async fn send_focus(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    focus: FocusInfo,
) -> bool {
    let mut payload = serde_json::to_value(focus).unwrap_or_else(|_| json!({"kind": "none"}));
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("type".into(), json!("focus"));
    }
    send_json(sink, &payload).await
}

async fn serve(
    socket: WebSocket,
    bridge: MobileBridge,
    mut lease_rx: watch::Receiver<u64>,
    generation: u64,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let mut events = bridge.subscribe();
    let _ = bridge.enable_target_discovery().await;
    let mut state = StreamState::new(bridge);
    let _ = send_json(&mut ws_tx, &state.meta_payload().await).await;

    let mut superseded = false;
    loop {
        tokio::select! {
            biased;
            was_superseded = lease_ended(&mut lease_rx, generation) => {
                superseded = was_superseded;
                break;
            }
            incoming = ws_rx.next() => {
                let Some(Ok(message)) = incoming else {
                    break;
                };
                match message {
                    Message::Text(text) => {
                        let Ok(cmd) = serde_json::from_str::<ClientMessage>(&text) else {
                            continue;
                        };
                        if !handle_client_message(&mut state, &mut ws_tx, cmd).await {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    Message::Ping(payload) => {
                        if ws_tx.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            event = events.recv() => {
                match event {
                    Ok(cdp) => {
                        if !handle_cdp_event(&mut state, &mut ws_tx, cdp).await {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
    state.cleanup(superseded).await;
    let _ = ws_tx.close().await;
}

async fn handle_client_message(
    state: &mut StreamState,
    ws_tx: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    cmd: ClientMessage,
) -> bool {
    match cmd {
        ClientMessage::Resize { width, height, dpr } => {
            if let Err(error) = state.apply_viewport(width, height, dpr).await {
                return send_json(
                    ws_tx,
                    &json!({"type": "error", "message": error.to_string()}),
                )
                .await;
            }
            send_json(ws_tx, &state.meta_payload().await).await
        }
        ClientMessage::Tap { x, y } => {
            match state
                .bridge
                .tap_and_inspect(&state.active_session, x, y)
                .await
            {
                Ok(focus) => send_focus(ws_tx, focus).await,
                Err(_) => true,
            }
        }
        ClientMessage::Scroll { x, y, dx, dy } => {
            let _ = state
                .bridge
                .wheel(&state.active_session, x, y, dx, dy)
                .await;
            true
        }
        ClientMessage::Text { text } => {
            let _ = state.bridge.insert_text(&state.active_session, &text).await;
            true
        }
        ClientMessage::Key { key, shift, ctrl } => {
            let _ = state
                .bridge
                .dispatch_key(&state.active_session, &key, shift, ctrl)
                .await;
            if key == "Tab"
                && let Ok(focus) = state.bridge.inspect_focus(&state.active_session).await
            {
                return send_focus(ws_tx, focus).await;
            }
            true
        }
        ClientMessage::Select { indices } => {
            let _ = state
                .bridge
                .select_options(&state.active_session, &indices)
                .await;
            true
        }
        ClientMessage::Nav { action } => {
            let _ = state
                .bridge
                .navigate_history(&state.active_session, &action)
                .await;
            send_json(ws_tx, &state.meta_payload().await).await
        }
        ClientMessage::Tab { action, id } => {
            match action.as_str() {
                "switch" => {
                    let _ = state.switch_target(&id).await;
                }
                "close" if state.bridge.close_target(&id).await.is_ok() => {
                    if let Some(sess) = state.extra_sessions.remove(&id) {
                        state.bridge.detach_target(&sess).await;
                    }
                    if state.active_target == id {
                        let primary = state.bridge.primary_target().to_owned();
                        let _ = state.switch_target(&primary).await;
                    }
                }
                _ => {}
            }
            send_json(ws_tx, &state.meta_payload().await).await
        }
    }
}

async fn handle_cdp_event(
    state: &mut StreamState,
    ws_tx: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    cdp: Value,
) -> bool {
    let Some(method) = cdp["method"].as_str() else {
        return true;
    };
    match method {
        "Page.screencastFrame"
            if cdp["sessionId"].as_str() == Some(state.active_session.as_str()) =>
        {
            if let Some(frame_id) = cdp["params"]["sessionId"].as_u64() {
                state
                    .bridge
                    .ack_screencast(&state.active_session, frame_id)
                    .await;
            }
            if let Some(bytes) = cdp["params"]["data"]
                .as_str()
                .and_then(|data| STANDARD.decode(data).ok())
            {
                return ws_tx.send(Message::Binary(bytes.into())).await.is_ok();
            }
            true
        }
        "Page.frameNavigated"
            if cdp["sessionId"].as_str() == Some(state.active_session.as_str())
                && cdp["params"]["frame"]["parentId"].is_null() =>
        {
            send_json(ws_tx, &state.meta_payload().await).await
        }
        "Page.navigatedWithinDocument"
            if cdp["sessionId"].as_str() == Some(state.active_session.as_str()) =>
        {
            send_json(ws_tx, &state.meta_payload().await).await
        }
        "Target.targetCreated" => {
            let info = &cdp["params"]["targetInfo"];
            if let Some(target_id) = info["targetId"].as_str()
                && info["type"].as_str() == Some("page")
                && !info["url"]
                    .as_str()
                    .is_some_and(|u| u.starts_with("devtools://"))
                && target_id != state.active_target
            {
                let _ = state.switch_target(target_id).await;
                return send_json(ws_tx, &state.meta_payload().await).await;
            }
            true
        }
        "Target.targetDestroyed" => {
            if let Some(target_id) = cdp["params"]["targetId"].as_str() {
                state.extra_sessions.remove(target_id);
                if target_id == state.active_target {
                    let primary = state.bridge.primary_target().to_owned();
                    let _ = state.switch_target(&primary).await;
                }
                return send_json(ws_tx, &state.meta_payload().await).await;
            }
            true
        }
        "Target.targetInfoChanged"
            if cdp["params"]["targetInfo"]["type"].as_str() == Some("page")
                && !cdp["params"]["targetInfo"]["url"]
                    .as_str()
                    .is_some_and(|u| u.starts_with("devtools://")) =>
        {
            send_json(ws_tx, &state.meta_payload().await).await
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devtools::DevTools;
    use axum::{Router, routing::get};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream, UnixStream};

    async fn connect_ws(addr: std::net::SocketAddr) -> anyhow::Result<TcpStream> {
        let mut ws = TcpStream::connect(addr).await?;
        let key = STANDARD.encode([0u8; 16]);
        let upgrade = format!(
            "GET /ws HTTP/1.1\r\nHost: {addr}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        ws.write_all(upgrade.as_bytes()).await?;
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            ws.read_exact(&mut b).await?;
            head.push(b[0]);
        }
        assert!(head.starts_with(b"HTTP/1.1 101"));
        Ok(ws)
    }

    async fn send_frame(ws: &mut TcpStream, opcode: u8, payload: &[u8]) -> anyhow::Result<()> {
        let mask = [1u8, 2, 3, 4];
        let mut frame = vec![0x80 | opcode, 0x80 | (payload.len() as u8)];
        frame.extend_from_slice(&mask);
        for (i, byte) in payload.iter().enumerate() {
            frame.push(byte ^ mask[i % 4]);
        }
        ws.write_all(&frame).await?;
        Ok(())
    }

    async fn recv_frame(ws: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
        let mut h = [0u8; 2];
        ws.read_exact(&mut h).await.ok()?;
        let opcode = h[0] & 0x0f;
        let len = match h[1] & 0x7f {
            126 => {
                let mut ext = [0u8; 2];
                ws.read_exact(&mut ext).await.ok()?;
                u16::from_be_bytes(ext) as usize
            }
            n => n as usize,
        };
        let mut data = vec![0u8; len];
        ws.read_exact(&mut data).await.ok()?;
        Some((opcode, data))
    }

    #[tokio::test]
    async fn lease_ended_distinguishes_supersede_from_drop() {
        let (tx, mut rx) = watch::channel(1u64);
        tx.send_replace(2);
        assert!(lease_ended(&mut rx, 1).await);

        let (tx2, mut rx2) = watch::channel(1u64);
        let waiter = tokio::spawn(async move { lease_ended(&mut rx2, 1).await });
        drop(tx2);
        assert!(!waiter.await.unwrap());
    }

    #[tokio::test]
    async fn serves_mobile_ws_events_errors_ping_and_cleanup() -> anyhow::Result<()> {
        let (client_stream, mut peer) = UnixStream::pair()?;
        let devtools = DevTools::from_stream(client_stream);
        let bridge = MobileBridge::for_test(devtools, "tab-1", "sess-1");

        let peer_task = tokio::spawn(async move {
            let mut cleared = false;
            let mut buf = Vec::new();
            let mut byte = [0u8; 1];
            while peer.read_exact(&mut byte).await.is_ok() {
                if byte[0] != 0 {
                    buf.push(byte[0]);
                    continue;
                }
                let req: Value = serde_json::from_slice(&buf)?;
                buf.clear();
                let id = req["id"].as_u64().unwrap();
                let method = req["method"].as_str().unwrap();
                let reply = match method {
                    "Emulation.setDeviceMetricsOverride"
                        if req["params"]["width"].as_u64() == Some(333) =>
                    {
                        json!({"id": id, "error": {"message": "resize rejected"}})
                    }
                    "Emulation.clearDeviceMetricsOverride" => {
                        cleared = true;
                        json!({"id": id, "result": {}})
                    }
                    "Target.getTargets" => json!({"id": id, "result": {"targetInfos": [
                        {"targetId": "tab-1", "type": "page", "url": "https://a.test/", "title": "A"},
                        {"targetId": "tab-2", "type": "page", "url": "https://b.test/", "title": "B"}
                    ]}}),
                    "Target.attachToTarget" => json!({"id": id, "result": {"sessionId": "sess-2"}}),
                    "Page.getNavigationHistory" => json!({"id": id, "result": {
                        "currentIndex": 0,
                        "entries": [{"id": 1, "url": "https://a.test/"}]
                    }}),
                    "Input.insertText" if req["params"]["text"] == "emit-events" => {
                        for ev in [
                            json!({"sessionId": "other", "method": "Page.screencastFrame", "params": {"data": "AAAA", "sessionId": 1}}),
                            json!({"sessionId": "sess-1", "method": "Page.screencastFrame", "params": {"data": "!!!", "sessionId": 2}}),
                            json!({"sessionId": "sess-1", "method": "Page.frameNavigated", "params": {"frame": {"id": "sub", "parentId": "main"}}}),
                            json!({"sessionId": "sess-1", "method": "Page.navigatedWithinDocument", "params": {"url": "https://a.test/#x"}}),
                            json!({"method": "Target.targetInfoChanged", "params": {"targetInfo": {"targetId": "tab-1", "type": "page", "url": "https://a.test/#x"}}}),
                            json!({"method": "Target.targetCreated", "params": {"targetInfo": {"targetId": "dt-1", "type": "page", "url": "devtools://app"}}}),
                            json!({"method": "Target.targetCreated", "params": {"targetInfo": {"targetId": "tab-2", "type": "page", "url": "https://b.test/"}}}),
                            json!({"method": "Target.targetDestroyed", "params": {"targetId": "tab-2"}}),
                            json!({"method": "Target.targetDestroyed", "params": {"targetId": "other-tab"}}),
                            json!({"method": "Unknown.event", "params": {}}),
                            json!({"params": {}}),
                        ] {
                            peer.write_all(&serde_json::to_vec(&ev)?).await?;
                            peer.write_all(b"\0").await?;
                        }
                        json!({"id": id, "result": {}})
                    }
                    "Input.dispatchMouseEvent" if req["params"]["x"].as_i64() == Some(-99) => {
                        json!({"id": id, "error": {"message": "tap failed"}})
                    }
                    _ => json!({"id": id, "result": {}}),
                };
                peer.write_all(&serde_json::to_vec(&reply)?).await?;
                peer.write_all(b"\0").await?;
            }
            Ok::<_, anyhow::Error>(cleared)
        });

        let (lease_tx, lease_rx) = watch::channel(1u64);
        let bridge_for_route = bridge.clone();
        let app = Router::new().route(
            "/ws",
            get(move |ws: WebSocketUpgrade| {
                let b = bridge_for_route.clone();
                let rx = lease_rx.clone();
                async move { ws.on_upgrade(move |socket| serve(socket, b, rx, 1)) }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let mut ws = connect_ws(addr).await?;
        let (op, first) = recv_frame(&mut ws).await.unwrap();
        assert_eq!(op, 1);
        assert!(String::from_utf8_lossy(&first).contains("\"type\":\"meta\""));
        send_frame(&mut ws, 1, b"not-json").await?;
        send_frame(&mut ws, 9, &[1, 2]).await?;
        send_frame(
            &mut ws,
            1,
            json!({"type": "resize", "width": 333, "height": 600})
                .to_string()
                .as_bytes(),
        )
        .await?;
        let mut saw_pong = false;
        let mut saw_error = false;
        while !(saw_pong && saw_error) {
            let (op, data) = recv_frame(&mut ws).await.unwrap();
            if op == 10 {
                saw_pong = true;
            } else if op == 1 && String::from_utf8_lossy(&data).contains("resize rejected") {
                saw_error = true;
            }
        }
        send_frame(
            &mut ws,
            1,
            json!({"type": "tap", "x": -99, "y": 10})
                .to_string()
                .as_bytes(),
        )
        .await?;
        send_frame(
            &mut ws,
            1,
            json!({"type": "text", "text": "emit-events"})
                .to_string()
                .as_bytes(),
        )
        .await?;
        send_frame(
            &mut ws,
            1,
            json!({"type": "tab", "action": "switch", "id": "tab-1"})
                .to_string()
                .as_bytes(),
        )
        .await?;
        send_frame(
            &mut ws,
            1,
            json!({"type": "tab", "action": "unknown", "id": "tab-1"})
                .to_string()
                .as_bytes(),
        )
        .await?;
        let _ = recv_frame(&mut ws).await;
        send_frame(&mut ws, 8, &[]).await?;
        drop(lease_tx);
        while let Some((op, _)) = recv_frame(&mut ws).await {
            if op == 8 {
                break;
            }
        }
        server.abort();
        drop(bridge);
        assert!(peer_task.await??);
        Ok(())
    }

    #[tokio::test]
    async fn superseded_mobile_ws_skips_clearing_primary_viewport() -> anyhow::Result<()> {
        let (client_stream, mut peer) = UnixStream::pair()?;
        let devtools = DevTools::from_stream(client_stream);
        let bridge = MobileBridge::for_test(devtools, "tab-1", "sess-1");

        let peer_task = tokio::spawn(async move {
            let mut cleared_primary = false;
            let mut buf = Vec::new();
            let mut byte = [0u8; 1];
            while peer.read_exact(&mut byte).await.is_ok() {
                if byte[0] != 0 {
                    buf.push(byte[0]);
                    continue;
                }
                let req: Value = serde_json::from_slice(&buf)?;
                buf.clear();
                let id = req["id"].as_u64().unwrap();
                let method = req["method"].as_str().unwrap();
                if method == "Emulation.clearDeviceMetricsOverride"
                    && req["sessionId"].as_str() == Some("sess-1")
                {
                    cleared_primary = true;
                }
                let result = match method {
                    "Target.getTargets" => json!({"targetInfos": [
                        {"targetId": "tab-1", "type": "page", "url": "https://a.test/", "title": "A"},
                        {"targetId": "tab-2", "type": "page", "url": "https://b.test/", "title": "B"}
                    ]}),
                    "Target.attachToTarget" => json!({"sessionId": "sess-2"}),
                    "Page.getNavigationHistory" => json!({
                        "currentIndex": 0,
                        "entries": [{"id": 1, "url": "https://a.test/"}]
                    }),
                    _ => json!({}),
                };
                peer.write_all(&serde_json::to_vec(&json!({"id": id, "result": result}))?)
                    .await?;
                peer.write_all(b"\0").await?;
            }
            Ok::<_, anyhow::Error>(cleared_primary)
        });

        let (lease_tx, lease_rx) = watch::channel(1u64);
        let bridge_for_route = bridge.clone();
        let app = Router::new().route(
            "/ws",
            get(move |ws: WebSocketUpgrade| {
                let b = bridge_for_route.clone();
                let rx = lease_rx.clone();
                async move { ws.on_upgrade(move |socket| serve(socket, b, rx, 1)) }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let mut ws = connect_ws(addr).await?;
        let _ = recv_frame(&mut ws).await;
        send_frame(
            &mut ws,
            1,
            json!({"type": "tab", "action": "switch", "id": "tab-2"})
                .to_string()
                .as_bytes(),
        )
        .await?;
        let _ = recv_frame(&mut ws).await;
        send_frame(
            &mut ws,
            1,
            json!({"type": "tab", "action": "switch", "id": "tab-1"})
                .to_string()
                .as_bytes(),
        )
        .await?;
        let _ = recv_frame(&mut ws).await;
        send_frame(
            &mut ws,
            1,
            json!({"type": "tab", "action": "switch", "id": "tab-2"})
                .to_string()
                .as_bytes(),
        )
        .await?;
        let _ = recv_frame(&mut ws).await;
        lease_tx.send_replace(2);
        while let Some((op, _)) = recv_frame(&mut ws).await {
            if op == 8 {
                break;
            }
        }
        server.abort();
        drop(bridge);
        assert!(!peer_task.await??);
        Ok(())
    }
}
