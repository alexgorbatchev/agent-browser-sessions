use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

pub const DEADLINE: Duration = Duration::from_secs(7);

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Snapshot,
    Click { reference: String },
}

impl Action {
    pub fn sends_input(&self) -> bool {
        matches!(self, Self::Click { .. })
    }

    pub fn validate(&self) -> bool {
        match self {
            Self::Snapshot => true,
            Self::Click { reference } => reference.strip_prefix("@e").is_some_and(|number| {
                !number.is_empty()
                    && number.len() <= 8
                    && number.bytes().all(|b| b.is_ascii_digit())
            }),
        }
    }
}

pub async fn run(home: &Path, endpoint: &str, lease: &str, action: Action) -> Result<Value> {
    let mut command = Command::new("agent-browser");
    command
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home)
        .env("AGENT_BROWSER_AUTOSAVE_INTERVAL_MS", "0")
        .env("AGENT_BROWSER_DEFAULT_TIMEOUT", "3000")
        .current_dir(home)
        .args([
            "--session",
            lease,
            "--cdp",
            endpoint,
            "--json",
            "--idle-timeout",
            "30s",
        ]);
    let snapshot = match &action {
        Action::Snapshot => {
            command.args(["snapshot", "-i"]);
            true
        }
        Action::Click { reference } => {
            command.args(["click", reference]);
            false
        }
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("start agent-browser")?;
    let mut output = Vec::new();
    let max_bytes = 256 * 1024;
    timeout(DEADLINE, async {
        child
            .stdout
            .take()
            .context("agent-browser output unavailable")?
            .take(max_bytes + 1)
            .read_to_end(&mut output)
            .await?;
        ensure!(
            output.len() <= max_bytes as usize,
            "agent-browser result too large"
        );
        ensure!(child.wait().await?.success(), "agent-browser action failed");
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("agent-browser request timed out")??;
    let reply: Value = serde_json::from_slice(&output)?;
    ensure!(reply["success"] == true, "agent-browser action failed");
    if snapshot {
        let snapshot = reply["data"]["snapshot"]
            .as_str()
            .context("snapshot unavailable")?;
        Ok(json!({"snapshot": snapshot}))
    } else {
        Ok(json!({"ok": true}))
    }
}
