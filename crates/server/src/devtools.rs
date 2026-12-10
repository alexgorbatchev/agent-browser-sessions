use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    os::{fd::AsRawFd, unix::net::UnixStream as StdUnixStream},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
    process::{Child, Command},
    time::timeout,
};

const MAX_FRAME: usize = 24 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(8);

pub struct DevTools {
    stream: BufReader<UnixStream>,
    frame: Vec<u8>,
    next_id: u64,
    ready_loaders: VecDeque<(String, String)>,
    pub healthy: bool,
}

impl DevTools {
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
        Ok((
            child,
            Self {
                stream: BufReader::new(broker),
                frame: Vec::new(),
                next_id: 0,
                ready_loaders: VecDeque::new(),
                healthy: true,
            },
        ))
    }

    async fn receive(&mut self) -> Result<Value> {
        loop {
            let chunk = self.stream.fill_buf().await?;
            ensure!(!chunk.is_empty(), "Chromium closed its DevTools pipe");
            let end = chunk.iter().position(|&byte| byte == 0);
            let consumed = end.map_or(chunk.len(), |index| index + 1);
            let data = &chunk[..end.unwrap_or(chunk.len())];
            ensure!(
                self.frame.len() + data.len() <= MAX_FRAME,
                "DevTools response too large"
            );
            self.frame.extend_from_slice(data);
            self.stream.consume(consumed);
            if end.is_some() {
                let result = serde_json::from_slice(&self.frame);
                self.frame.clear();
                return Ok(result?);
            }
        }
    }

    async fn message(&mut self) -> Result<Value> {
        let message = self.receive().await?;
        if message["method"] == "Page.lifecycleEvent"
            && message["params"]["name"] == "DOMContentLoaded"
            && let (Some(session), Some(loader)) = (
                message["sessionId"].as_str(),
                message["params"]["loaderId"].as_str(),
            )
        {
            if self.ready_loaders.len() == 32 {
                self.ready_loaders.pop_front();
            }
            self.ready_loaders
                .push_back((session.into(), loader.into()));
        }
        Ok(message)
    }

    pub async fn call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        self.call_with_timeout(session, method, params, DEADLINE)
            .await
    }

    pub async fn call_with_timeout(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value> {
        ensure!(self.healthy, "Chromium DevTools pipe is unavailable");
        let id = self.next_id;
        self.next_id += 1;
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(0);
        // If the operation is cancelled or the stream fails mid-message, retire
        // the connection instead of sending commands on an uncertain byte stream.
        self.healthy = false;
        let response = timeout(limit, async {
            self.stream.write_all(&bytes).await?;
            loop {
                let response = self.message().await?;
                if response["id"].as_u64() == Some(id) {
                    return Ok::<_, anyhow::Error>(response);
                }
            }
        })
        .await
        .context("Chromium DevTools request timed out")??;
        self.healthy = true;
        if let Some(error) = response.get("error") {
            if error["message"] == "Session with given id not found."
                || error["message"] == "Session with given id not found"
            {
                self.healthy = false;
            }
            bail!("Chromium rejected {method}");
        }
        Ok(response["result"].clone())
    }

    pub async fn wait_for_document(&mut self, session: &str, loader: &str) -> Result<()> {
        timeout(Duration::from_secs(18), async {
            while !self
                .ready_loaders
                .iter()
                .any(|(s, l)| s == session && l == loader)
            {
                if self.message().await.is_err() {
                    self.healthy = false;
                    bail!("Chromium closed the navigation stream");
                }
            }
            Ok(())
        })
        .await
        .context("Chromium navigation timed out")?
    }
}
