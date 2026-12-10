use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

pub const DEADLINE: Duration = Duration::from_secs(10);

fn default_true() -> bool {
    true
}

fn default_scroll_px() -> u16 {
    500
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

impl ScrollDirection {
    fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Snapshot {
        #[serde(default)]
        selector: Option<String>,
        #[serde(default)]
        compact: bool,
        #[serde(default)]
        depth: Option<u8>,
        #[serde(default = "default_true")]
        interactive: bool,
    },
    Click {
        reference: String,
    },
    Fill {
        reference: String,
        text: String,
    },
    Hover {
        reference: String,
    },
    ScrollIntoView {
        reference: String,
    },
    Scroll {
        direction: ScrollDirection,
        #[serde(default = "default_scroll_px")]
        amount: u16,
        #[serde(default)]
        selector: Option<String>,
    },
    Press {
        key: String,
    },
}

fn valid_ref(reference: &str) -> bool {
    reference.strip_prefix("@e").is_some_and(|number| {
        !number.is_empty() && number.len() <= 8 && number.bytes().all(|b| b.is_ascii_digit())
    })
}

fn valid_selector(selector: &str) -> bool {
    let trimmed = selector.trim();
    !trimmed.is_empty() && trimmed.len() <= 512 && !trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 32
        && !key.starts_with('-')
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'_')
}

impl Action {
    pub fn sends_input(&self) -> bool {
        !matches!(self, Self::Snapshot { .. })
    }

    pub fn validate(&self) -> bool {
        match self {
            Self::Snapshot {
                selector, depth, ..
            } => {
                selector.as_deref().is_none_or(valid_selector)
                    && depth.is_none_or(|d| (1..=20).contains(&d))
            }
            Self::Click { reference }
            | Self::Hover { reference }
            | Self::ScrollIntoView { reference } => valid_ref(reference),
            Self::Fill { reference, text } => valid_ref(reference) && text.len() <= 65_536,
            Self::Scroll {
                amount, selector, ..
            } => (1..=10_000).contains(amount) && selector.as_deref().is_none_or(valid_selector),
            Self::Press { key } => valid_key(key),
        }
    }

    fn args(&self) -> Vec<String> {
        match self {
            Self::Snapshot {
                selector,
                compact,
                depth,
                interactive,
            } => {
                let mut args = vec!["snapshot".into()];
                if *interactive {
                    args.push("-i".into());
                }
                if *compact {
                    args.push("-c".into());
                }
                if let Some(depth) = depth {
                    args.push("-d".into());
                    args.push(depth.to_string());
                }
                if let Some(selector) = selector {
                    args.push("-s".into());
                    args.push(selector.clone());
                }
                args
            }
            Self::Click { reference } => vec!["click".into(), reference.clone()],
            Self::Fill { reference, text } => {
                vec!["fill".into(), reference.clone(), "--".into(), text.clone()]
            }
            Self::Hover { reference } => vec!["hover".into(), reference.clone()],
            Self::ScrollIntoView { reference } => {
                vec!["scrollintoview".into(), reference.clone()]
            }
            Self::Scroll {
                direction,
                amount,
                selector,
            } => {
                let mut args = vec![
                    "scroll".into(),
                    direction.as_str().into(),
                    amount.to_string(),
                ];
                if let Some(selector) = selector {
                    args.push("--selector".into());
                    args.push(selector.clone());
                }
                args
            }
            Self::Press { key } => vec!["press".into(), "--".into(), key.clone()],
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
        .env("AGENT_BROWSER_DEFAULT_TIMEOUT", "5000")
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
    let snapshot = matches!(action, Action::Snapshot { .. });
    command.args(action.args());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_builds_programmatic_actions() {
        let snap: Action = serde_json::from_value(json!({"kind": "snapshot"})).unwrap();
        assert!(!snap.sends_input());
        assert!(snap.validate());
        assert_eq!(snap.args(), vec!["snapshot", "-i"]);

        let scoped: Action = serde_json::from_value(json!({
            "kind": "snapshot",
            "selector": "main",
            "compact": true,
            "depth": 4,
            "interactive": false
        }))
        .unwrap();
        assert!(scoped.validate());
        assert_eq!(
            scoped.args(),
            vec!["snapshot", "-c", "-d", "4", "-s", "main"]
        );

        let bad_depth: Action = serde_json::from_value(json!({
            "kind": "snapshot",
            "depth": 0
        }))
        .unwrap();
        assert!(!bad_depth.validate());

        let fill: Action = serde_json::from_value(json!({
            "kind": "fill",
            "reference": "@e12",
            "text": "--flag-like"
        }))
        .unwrap();
        assert!(fill.sends_input());
        assert!(fill.validate());
        assert_eq!(fill.args(), vec!["fill", "@e12", "--", "--flag-like"]);

        let scroll: Action = serde_json::from_value(json!({
            "kind": "scroll",
            "direction": "down",
            "amount": 600,
            "selector": ".list"
        }))
        .unwrap();
        assert!(scroll.sends_input());
        assert!(scroll.validate());
        assert_eq!(
            scroll.args(),
            vec!["scroll", "down", "600", "--selector", ".list"]
        );

        let press: Action = serde_json::from_value(json!({
            "kind": "press",
            "key": "Control+a"
        }))
        .unwrap();
        assert!(press.validate());
        assert_eq!(press.args(), vec!["press", "--", "Control+a"]);

        let bad_press: Action = serde_json::from_value(json!({
            "kind": "press",
            "key": "--bad"
        }))
        .unwrap();
        assert!(!bad_press.validate());

        let hover: Action = serde_json::from_value(json!({
            "kind": "hover",
            "reference": "@e3"
        }))
        .unwrap();
        assert!(hover.validate());
        assert_eq!(hover.args(), vec!["hover", "@e3"]);

        let into_view: Action = serde_json::from_value(json!({
            "kind": "scroll_into_view",
            "reference": "@e7"
        }))
        .unwrap();
        assert!(into_view.validate());
        assert_eq!(into_view.args(), vec!["scrollintoview", "@e7"]);
    }
}
