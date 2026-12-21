use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    os::{fd::AsRawFd, unix::net::UnixStream as StdUnixStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    process::{Child, Command},
    sync::{Mutex, Notify, broadcast, oneshot},
    task::JoinHandle,
    time::timeout,
};

const MAX_FRAME: usize = 24 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(8);
const EVENT_CAPACITY: usize = 128;

#[derive(Clone)]
pub struct DevTools {
    inner: Arc<Inner>,
}

struct Inner {
    writer: Mutex<OwnedWriteHalf>,
    next_id: AtomicU64,
    pending: std::sync::Mutex<HashMap<u64, oneshot::Sender<Value>>>,
    ready_loaders: std::sync::Mutex<VecDeque<(String, String)>>,
    loader_notify: Notify,
    events: broadcast::Sender<Value>,
    healthy: AtomicBool,
    reader: std::sync::Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(handle) = self.reader.get_mut().ok().and_then(Option::take) {
            handle.abort();
        }
    }
}

struct PendingGuard<'a> {
    inner: &'a Inner,
    id: u64,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.inner.pending.lock() {
            pending.remove(&self.id);
        }
    }
}

impl DevTools {
    pub fn from_stream(stream: UnixStream) -> Self {
        let (read_half, write_half) = stream.into_split();
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let inner = Arc::new(Inner {
            writer: Mutex::new(write_half),
            next_id: AtomicU64::new(0),
            pending: std::sync::Mutex::new(HashMap::new()),
            ready_loaders: std::sync::Mutex::new(VecDeque::new()),
            loader_notify: Notify::new(),
            events,
            healthy: AtomicBool::new(true),
            reader: std::sync::Mutex::new(None),
        });
        let reader_inner = Arc::downgrade(&inner);
        let handle = tokio::spawn(async move {
            read_loop(read_half, reader_inner).await;
        });
        if let Ok(mut slot) = inner.reader.lock() {
            *slot = Some(handle);
        }
        Self { inner }
    }

    pub fn launch(mut command: Command) -> Result<(Child, Self)> {
        let (broker, chromium) = StdUnixStream::pair()?;
        broker.set_nonblocking(true)?;
        let broker = UnixStream::from_std(broker)?;
        let chromium = rustix::io::fcntl_dupfd_cloexec(&chromium, 5)?;
        // Chromium reads on fd 3 and writes on fd 4. The child-side socket
        // supports both directions. Only the forked child changes descriptors.
        // SAFETY: The source stays open, cannot alias either destination, and
        // dup2 is async-signal-safe. No parent-owned descriptors are modified.
        unsafe {
            command.pre_exec(move || {
                for target in [3, 4] {
                    if libc::dup2(chromium.as_raw_fd(), target) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        let child = command.spawn().context("start Chromium")?;
        Ok((child, Self::from_stream(broker)))
    }

    pub fn is_healthy(&self) -> bool {
        self.inner.healthy.load(Ordering::Acquire)
    }

    pub fn mark_unhealthy(&self) {
        self.inner.healthy.store(false, Ordering::Release);
        self.inner.loader_notify.notify_waiters();
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Value> {
        self.inner.events.subscribe()
    }

    pub async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        self.call_with_timeout(session, method, params, DEADLINE)
            .await
    }

    pub async fn call_with_timeout(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value> {
        ensure!(self.is_healthy(), "Chromium DevTools pipe is unavailable");
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(0);

        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self
                .inner
                .pending
                .lock()
                .map_err(|_| anyhow::anyhow!("DevTools pending lock poisoned"))?;
            pending.insert(id, tx);
        }
        let _guard = PendingGuard {
            inner: &self.inner,
            id,
        };

        let write_result = timeout(limit, async {
            let mut writer = self.inner.writer.lock().await;
            writer.write_all(&bytes).await
        })
        .await;
        match write_result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                self.mark_unhealthy();
                return Err(error).context("write Chromium DevTools command");
            }
            Err(_) => {
                self.mark_unhealthy();
                bail!("Chromium DevTools write timed out");
            }
        }

        let response = timeout(limit, rx)
            .await
            .context("Chromium DevTools request timed out")?
            .map_err(|_| anyhow::anyhow!("Chromium closed its DevTools pipe"))?;

        if let Some(error) = response.get("error") {
            let detail = error["message"].as_str().unwrap_or("");
            bail!("Chromium rejected {method}: {detail}");
        }
        Ok(response["result"].clone())
    }

    pub async fn wait_for_document(&self, session: &str, loader: &str) -> Result<()> {
        timeout(Duration::from_secs(18), async {
            loop {
                let notified = self.inner.loader_notify.notified();
                {
                    let loaders = self
                        .inner
                        .ready_loaders
                        .lock()
                        .map_err(|_| anyhow::anyhow!("DevTools loader lock poisoned"))?;
                    if loaders.iter().any(|(s, l)| s == session && l == loader) {
                        return Ok(());
                    }
                }
                ensure!(self.is_healthy(), "Chromium closed the navigation stream");
                notified.await;
            }
        })
        .await
        .context("Chromium navigation timed out")?
    }
}

async fn receive_frame(
    reader: &mut BufReader<OwnedReadHalf>,
    frame: &mut Vec<u8>,
) -> Result<Value> {
    loop {
        let chunk = reader.fill_buf().await?;
        ensure!(!chunk.is_empty(), "Chromium closed its DevTools pipe");
        let end = chunk.iter().position(|&byte| byte == 0);
        let consumed = end.map_or(chunk.len(), |index| index + 1);
        let data = &chunk[..end.unwrap_or(chunk.len())];
        ensure!(
            frame.len() + data.len() <= MAX_FRAME,
            "DevTools response too large"
        );
        frame.extend_from_slice(data);
        reader.consume(consumed);
        if end.is_some() {
            let result = serde_json::from_slice(frame);
            frame.clear();
            return Ok(result?);
        }
    }
}

async fn read_loop(read_half: OwnedReadHalf, weak: std::sync::Weak<Inner>) {
    let mut reader = BufReader::new(read_half);
    let mut frame = Vec::new();
    while let Ok(message) = receive_frame(&mut reader, &mut frame).await {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        if let Some(id) = message["id"].as_u64() {
            if let Ok(mut pending) = inner.pending.lock()
                && let Some(tx) = pending.remove(&id)
            {
                let _ = tx.send(message);
            }
            continue;
        }
        if message["method"] == "Page.lifecycleEvent"
            && message["params"]["name"] == "DOMContentLoaded"
            && let (Some(session), Some(loader)) = (
                message["sessionId"].as_str(),
                message["params"]["loaderId"].as_str(),
            )
            && let Ok(mut loaders) = inner.ready_loaders.lock()
        {
            if loaders.len() == 32 {
                loaders.pop_front();
            }
            loaders.push_back((session.into(), loader.into()));
            inner.loader_notify.notify_waiters();
        }
        let _ = inner.events.send(message);
    }
    if let Some(inner) = weak.upgrade() {
        inner.healthy.store(false, Ordering::Release);
        if let Ok(mut pending) = inner.pending.lock() {
            pending.clear();
        }
        inner.loader_notify.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn routes_replies_lifecycle_events_and_broadcast_events() -> Result<()> {
        let (client_stream, mut peer) = UnixStream::pair()?;
        let devtools = DevTools::from_stream(client_stream);
        let mut events = devtools.subscribe();

        let peer_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            let mut byte = [0u8; 1];
            while peer.read_exact(&mut byte).await.is_ok() {
                if byte[0] == 0 {
                    let req: Value = serde_json::from_slice(&buf)?;
                    buf.clear();
                    let id = req["id"].as_u64().unwrap();
                    let method = req["method"].as_str().unwrap();
                    if method == "Page.navigate" {
                        let ev = json!({
                            "sessionId": "s1",
                            "method": "Page.lifecycleEvent",
                            "params": {"name": "DOMContentLoaded", "loaderId": "L1"}
                        });
                        peer.write_all(&serde_json::to_vec(&ev)?).await?;
                        peer.write_all(b"\0").await?;
                        let reply = json!({"id": id, "result": {"loaderId": "L1"}});
                        peer.write_all(&serde_json::to_vec(&reply)?).await?;
                        peer.write_all(b"\0").await?;
                    } else if method == "Fail.method" {
                        let reply = json!({"id": id, "error": {"message": "nope"}});
                        peer.write_all(&serde_json::to_vec(&reply)?).await?;
                        peer.write_all(b"\0").await?;
                    } else {
                        let frame = json!({
                            "sessionId": "s1",
                            "method": "Page.screencastFrame",
                            "params": {"data": "AAAA", "sessionId": 7}
                        });
                        peer.write_all(&serde_json::to_vec(&frame)?).await?;
                        peer.write_all(b"\0").await?;
                        let reply = json!({"id": id, "result": {"ok": true}});
                        peer.write_all(&serde_json::to_vec(&reply)?).await?;
                        peer.write_all(b"\0").await?;
                    }
                } else {
                    buf.push(byte[0]);
                }
            }
            Ok::<_, anyhow::Error>(())
        });

        let nav = devtools
            .call(
                Some("s1"),
                "Page.navigate",
                json!({"url": "https://a.test"}),
            )
            .await?;
        assert_eq!(nav["loaderId"], "L1");
        devtools.wait_for_document("s1", "L1").await?;
        let first_event = events.recv().await?;
        assert_eq!(first_event["method"], "Page.lifecycleEvent");

        let ok = devtools
            .call(Some("s1"), "Page.startScreencast", json!({}))
            .await?;
        assert_eq!(ok["ok"], true);
        let frame_event = events.recv().await?;
        assert_eq!(frame_event["method"], "Page.screencastFrame");
        assert_eq!(frame_event["params"]["sessionId"], 7);

        let err = devtools
            .call(Some("s1"), "Fail.method", json!({}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("nope"));
        assert!(devtools.is_healthy());

        drop(devtools);
        peer_task.await??;
        Ok(())
    }

    #[tokio::test]
    async fn marks_unhealthy_when_peer_closes() -> Result<()> {
        let (client_stream, peer) = UnixStream::pair()?;
        let devtools = DevTools::from_stream(client_stream);
        drop(peer);
        let err = devtools
            .wait_for_document("s1", "missing")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("closed"));
        assert!(!devtools.is_healthy());
        assert!(
            devtools
                .call(None, "Target.getTargets", json!({}))
                .await
                .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn times_out_stalled_calls_and_caps_lifecycle_loader_history() -> Result<()> {
        let (client_stream, mut peer) = UnixStream::pair()?;
        let devtools = DevTools::from_stream(client_stream);
        for i in 0..34 {
            let ev = json!({
                "sessionId": "s1",
                "method": "Page.lifecycleEvent",
                "params": {"name": "DOMContentLoaded", "loaderId": format!("L{i}")}
            });
            peer.write_all(&serde_json::to_vec(&ev)?).await?;
            peer.write_all(b"\0").await?;
        }
        devtools.wait_for_document("s1", "L33").await?;
        let err = devtools
            .call_with_timeout(
                Some("s1"),
                "Page.stall",
                json!({}),
                Duration::from_millis(30),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("timed out"));
        assert!(devtools.is_healthy());
        devtools.mark_unhealthy();
        assert!(!devtools.is_healthy());
        Ok(())
    }
}
