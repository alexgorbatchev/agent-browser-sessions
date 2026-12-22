use std::env;
use std::error::Error;
use std::io::{self, IsTerminal, Read, Write};
use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use comfy_table::{ContentArrangement, Table, presets::UTF8_HORIZONTAL_ONLY};
use rmcp::schemars::{self, JsonSchema};
use serde_json::{Value, json};
use url::Url;

const SKILL: &str = "Install the agent-browser-sessions skill using the Skills CLI:\n\n  npx skills add alexgorbatchev/agent-browser-sessions --skill agent-browser-sessions\n\nSkill:\n\n  https://github.com/alexgorbatchev/agent-browser-sessions/tree/main/skills/agent-browser-sessions\n";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
#[command(version, about, disable_help_subcommand = false)]
struct Cli {
    /// Output compact JSON for service responses.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Operation,
}

#[derive(clap::Args, serde::Serialize)]
#[group(required = true, multiple = true)]
struct Edits {
    /// New account name.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    /// Starting page on the original site.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    /// Page to check on the same site. Pass an empty string to use the starting page.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    check_url: Option<String>,
    /// Signed-in CSS selector. Use an empty string to clear it with checks off.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    ready_selector: Option<String>,
    /// Check interval in seconds (at least 30, or 0 to disable).
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_seconds: Option<u64>,
}

#[derive(Subcommand)]
enum Operation {
    /// List accessible browser profiles and their current status.
    List,
    /// Read recent session, sign-in and access activity visible to this credential.
    Logs {
        /// Limit the activity to one session ID.
        id: Option<String>,
        /// Filter to session, sign-in or access events.
        #[arg(long, value_enum)]
        category: Option<AuditCategory>,
        /// Fetch an older page using next_before from the previous response.
        #[arg(long)]
        before: Option<i64>,
        /// Number of events to return (1–200).
        #[arg(long)]
        limit: Option<u16>,
    },
    /// Inspect a single session.
    Inspect { id: String },
    /// Change one or more settings on an existing session (operator).
    ///
    /// Supply at least one setting. Omitted settings keep their current values.
    #[command(override_usage = "agent-browser-sessions edit <ID> [OPTIONS]")]
    Edit {
        /// Session ID shown by the list command.
        id: String,
        #[command(flatten)]
        settings: Edits,
    },
    /// Close the browser and suspend access, checks and alerts (operator).
    Pause {
        /// Session ID shown by the list command.
        id: String,
    },
    /// Re-enable a paused session (operator).
    Resume {
        /// Session ID shown by the list command.
        id: String,
    },
    /// Stop a session and move it to the dashboard archive (operator).
    Archive {
        /// Session ID shown by the list command.
        id: String,
    },
    /// Return an archived session to its previous state (operator).
    Restore {
        /// Session ID shown by the list command.
        id: String,
    },
    /// Register a browser profile (operator).
    Create {
        id: String,
        #[arg(long)]
        label: String,
        #[arg(long)]
        url: Url,
        /// Interval between scheduled checks, in seconds.
        #[arg(long)]
        refresh_seconds: Option<u64>,
        /// CSS selector that confirms account access after a scheduled visit.
        #[arg(long)]
        ready_selector: Option<String>,
    },
    /// Create or resume a profile and return its private sign-in link.
    Provision {
        id: String,
        #[arg(long)]
        label: String,
        #[arg(long)]
        url: Url,
    },
    /// Find visible selectors for signed-in checks under the current lease.
    CheckCandidates { id: String },
    /// Verify a sign-in marker and enable scheduled checks under the current lease.
    EnableChecks {
        id: String,
        url: Url,
        selector: String,
    },
    /// Print the session viewer URL. Use --open for a local browser.
    Watch {
        id: String,
        #[arg(long)]
        open: bool,
    },
    /// Acquire agent control. The result contains the private lease ID.
    Acquire {
        id: String,
        /// Immediately replace an orphaned lease held by the same grant.
        #[arg(long)]
        force: bool,
    },
    /// Renew the current lease.
    Renew { id: String },
    /// Release the current lease.
    Release { id: String },
    /// Read the current page under the current lease.
    Read { id: String },
    /// Navigate the leased browser to a URL, optionally waiting for a selector or text.
    Navigate {
        id: String,
        url: Url,
        /// Optional CSS selector to wait for after navigation.
        #[arg(long)]
        wait_selector: Option<String>,
        /// Optional visible text to wait for after navigation.
        #[arg(long)]
        wait_text: Option<String>,
        /// Wait timeout in milliseconds (1-30000).
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Wait for a visible CSS selector, text, or bounded delay under the current lease.
    Wait {
        id: String,
        #[arg(long)]
        selector: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Scroll the page or a matching scrollable container under the current lease.
    Scroll {
        id: String,
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        x: i32,
        #[arg(long, default_value_t = 500, allow_hyphen_values = true)]
        y: i32,
        #[arg(long)]
        selector: Option<String>,
    },
    /// Click an element identified by its CSS selector.
    Click { id: String, selector: String },
    /// Fill an element with the exact UTF-8 text supplied on stdin.
    Fill { id: String, selector: String },
    /// Evaluate an async JavaScript function body supplied on stdin (requires allow_eval).
    Eval {
        id: String,
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Pause for human authentication.
    Challenge { id: String },
    /// Print installation instructions for the companion skill.
    Skill,
    /// Serve browser session tools with a scoped agent token.
    Mcp {
        /// Listen for authenticated Streamable HTTP instead of using stdio.
        #[arg(long)]
        listen: Option<SocketAddr>,
        /// Additional Host header allowed for private HTTP transport.
        #[arg(long, requires = "listen")]
        host: Vec<String>,
    },
}

#[derive(Clone, Copy, clap::ValueEnum, serde::Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AuditCategory {
    Session,
    Access,
    SignIn,
}

fn base_url() -> Result<Url> {
    let url = Url::parse(
        &env::var("BROWSER_SESSIONS_URL").unwrap_or_else(|_| "http://127.0.0.1:8080".into()),
    )?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "BROWSER_SESSIONS_URL must be an HTTP(S) URL without credentials, query, or fragment"
                .into(),
        );
    }
    Ok(url)
}

fn endpoint(base: &Url, parts: &[&str]) -> Result<Url> {
    let mut url = base.clone();
    let mut path = url.path_segments_mut().map_err(|_| "invalid service URL")?;
    path.pop_if_empty();
    for part in parts {
        if part.is_empty() || *part == "." || *part == ".." || part.contains('/') {
            return Err("invalid session identifier".into());
        }
        path.push(part);
    }
    drop(path);
    Ok(url)
}

#[derive(Clone)]
struct Service {
    base: Url,
    http: ureq::Agent,
    token: String,
}

impl Service {
    fn edit(&self, id: &str, settings: Edits) -> Result<Value> {
        let mut patch = serde_json::to_value(settings)?;
        if patch["check_url"] == "" {
            patch["check_url"] = Value::Null;
        }
        let url = endpoint(&self.base, &["api", "sessions", id])?;
        let response = self
            .http
            .patch(url.as_str())
            .header("Authorization", format!("Bearer {}", self.token))
            .send_json(patch)?;
        Self::read_response(response)
    }

    fn lifecycle(&self, id: &str, action: &str) -> Result<Value> {
        self.request(
            &["api", "sessions", id, "lifecycle"],
            Some(json!({"action": action})),
            false,
        )
    }

    fn connect(base: Url) -> Result<Self> {
        let token = env::var("BROWSER_SESSIONS_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .ok_or("set BROWSER_SESSIONS_TOKEN to a service API token")?;
        let http = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(45)))
            .build()
            .into();
        Ok(Self { base, http, token })
    }

    fn request(&self, path: &[&str], body: Option<Value>, leased: bool) -> Result<Value> {
        let lease = if leased {
            Some(
                env::var("BROWSER_SESSIONS_LEASE")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("set BROWSER_SESSIONS_LEASE to the acquired lease ID")?,
            )
        } else {
            None
        };
        self.send(path, body, lease.as_deref())
    }

    fn send(&self, path: &[&str], body: Option<Value>, lease: Option<&str>) -> Result<Value> {
        self.send_url(endpoint(&self.base, path)?, body, lease)
    }

    fn audit(
        &self,
        id: Option<String>,
        category: Option<AuditCategory>,
        before: Option<i64>,
        limit: Option<u16>,
    ) -> Result<Value> {
        let mut url = endpoint(&self.base, &["api", "audit"])?;
        {
            let mut query = url.query_pairs_mut();
            if let Some(id) = id {
                query.append_pair("session_id", &id);
            }
            if let Some(category) = category {
                query.append_pair(
                    "category",
                    match category {
                        AuditCategory::Session => "session",
                        AuditCategory::Access => "access",
                        AuditCategory::SignIn => "sign_in",
                    },
                );
            }
            if let Some(before) = before {
                query.append_pair("before", &before.to_string());
            }
            if let Some(limit) = limit {
                query.append_pair("limit", &limit.to_string());
            }
        }
        self.send_url(url, None, None)
    }

    fn send_url(&self, url: Url, body: Option<Value>, lease: Option<&str>) -> Result<Value> {
        let auth = format!("Bearer {}", self.token);
        let response = if let Some(payload) = body {
            let mut req = self.http.post(url.as_str()).header("Authorization", auth);
            if let Some(lease) = lease {
                req = req.header("X-Session-Lease", lease);
            }
            req.send_json(payload)?
        } else {
            self.http
                .get(url.as_str())
                .header("Authorization", auth)
                .call()?
        };
        Self::read_response(response)
    }

    fn read_response(mut response: ureq::http::Response<ureq::Body>) -> Result<Value> {
        let status = response.status();
        if !status.is_success() {
            let reason = response
                .body_mut()
                .with_config()
                .limit(8192)
                .read_json::<Value>()
                .ok()
                .and_then(|json| json.get("error")?.as_str().map(str::to_owned))
                .unwrap_or_else(|| status.canonical_reason().unwrap_or("request failed").into());
            return Err(format!("HTTP {}: {reason}", status.as_u16()).into());
        }
        if status.as_u16() == 204 {
            return Ok(json!({"ok":true}));
        }
        Ok(response
            .body_mut()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_json()?)
    }
}

impl Operation {
    fn execute(self, service: &Service) -> Result<Value> {
        match self {
            Self::Logs {
                id,
                category,
                before,
                limit,
            } => service.audit(id, category, before, limit),
            Self::List => service.request(&["api", "sessions"], None, false),
            Self::Inspect { id } => service.request(&["api", "sessions", &id], None, false),
            Self::Edit { id, settings } => service.edit(&id, settings),
            Self::Pause { id } => service.lifecycle(&id, "pause"),
            Self::Resume { id } => service.lifecycle(&id, "resume"),
            Self::Archive { id } => service.lifecycle(&id, "archive"),
            Self::Restore { id } => service.lifecycle(&id, "restore"),
            Self::Provision { id, label, url } => service.request(
                &["api", "provision"],
                Some(json!({"id":id,"label":label,"url":url.as_str()})),
                false,
            ),
            Self::EnableChecks { id, url, selector } => service.request(
                &["api", "sessions", &id, "schedule"],
                Some(json!({"url":url.as_str(),"ready_selector":selector})),
                true,
            ),
            Self::Create {
                id,
                label,
                url,
                refresh_seconds,
                ready_selector,
            } => {
                let mut data = json!({"id":id,"label":label,"url":url.as_str()});
                if let Some(v) = refresh_seconds {
                    data["refresh_seconds"] = v.into();
                }
                if let Some(v) = ready_selector {
                    data["ready_selector"] = v.into();
                }
                service.request(&["api", "sessions"], Some(data), false)
            }
            Self::Acquire { id, force } => {
                let body = if force {
                    json!({"force": true})
                } else {
                    json!({})
                };
                service.request(&["api", "sessions", &id, "acquire"], Some(body), false)
            }
            Self::Renew { id } => {
                service.request(&["api", "sessions", &id, "renew"], Some(json!({})), true)
            }
            Self::Release { id } => {
                service.request(&["api", "sessions", &id, "release"], Some(json!({})), true)
            }
            command => {
                let (id, data) = match command {
                    Self::CheckCandidates { id } => (id, json!({"action":"check_candidates"})),
                    Self::Read { id } => (id, json!({"action":"read"})),
                    Self::Navigate {
                        id,
                        url,
                        wait_selector,
                        wait_text,
                        timeout_ms,
                    } => {
                        let mut body = json!({"action":"navigate","url":url.as_str()});
                        if let Some(s) = wait_selector {
                            body["wait_selector"] = s.into();
                        }
                        if let Some(t) = wait_text {
                            body["wait_text"] = t.into();
                        }
                        if let Some(ms) = timeout_ms {
                            body["timeout_ms"] = ms.into();
                        }
                        (id, body)
                    }
                    Self::Wait {
                        id,
                        selector,
                        text,
                        timeout_ms,
                    } => {
                        let mut body = json!({"action":"wait"});
                        if let Some(s) = selector {
                            body["selector"] = s.into();
                        }
                        if let Some(t) = text {
                            body["text"] = t.into();
                        }
                        if let Some(ms) = timeout_ms {
                            body["timeout_ms"] = ms.into();
                        }
                        (id, body)
                    }
                    Self::Scroll { id, x, y, selector } => {
                        let mut body = json!({"action":"scroll","x":x,"y":y});
                        if let Some(s) = selector {
                            body["selector"] = s.into();
                        }
                        (id, body)
                    }
                    Self::Click { id, selector } => {
                        (id, json!({"action":"click","selector":selector}))
                    }
                    Self::Fill { id, selector } => {
                        if io::stdin().is_terminal() {
                            return Err("pipe the exact field value to stdin".into());
                        }
                        let mut text = String::new();
                        io::stdin().take(65537).read_to_string(&mut text)?;
                        if text.len() > 65536 {
                            return Err("field value exceeds 65536 bytes".into());
                        }
                        (id, json!({"action":"fill","selector":selector,"text":text}))
                    }
                    Self::Eval { id, timeout_ms } => {
                        if io::stdin().is_terminal() {
                            return Err("pipe the JavaScript body to stdin".into());
                        }
                        let mut script = String::new();
                        io::stdin().take(65537).read_to_string(&mut script)?;
                        if script.trim().is_empty() || script.len() > 65536 {
                            return Err("script must be between 1 and 65536 bytes".into());
                        }
                        let mut body = json!({"action":"eval","script":script});
                        if let Some(ms) = timeout_ms {
                            body["timeout_ms"] = ms.into();
                        }
                        (id, body)
                    }
                    Self::Challenge { id } => (id, json!({"action":"challenge"})),
                    _ => return Err("unexpected local operation".into()),
                };
                service.request(&["api", "sessions", &id, "action"], Some(data), true)
            }
        }
    }
}

fn run(cli: Cli, agent: bool) -> Result<()> {
    if let Operation::Mcp { listen, host } = cli.command {
        return mcp::run(Service::connect(base_url()?)?, listen, host);
    }
    let mut out = io::stdout().lock();
    match cli.command {
        Operation::Skill => out.write_all(SKILL.as_bytes())?,
        Operation::Watch { id, open } => {
            let mut url = base_url()?;
            if id.is_empty()
                || id.len() > 64
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return Err(
                    "session ID requires 1 to 64 lowercase letters, digits or hyphens".into(),
                );
            }
            url.set_fragment(Some(&format!("/sessions/{id}")));
            if open {
                open::that(url.as_str())?;
            }
            writeln!(out, "{url}")?;
        }
        cmd => {
            let list = matches!(cmd, Operation::List);
            let response = cmd.execute(&Service::connect(base_url()?)?)?;
            if cli.json || agent {
                serde_json::to_writer(&mut out, &response)?;
            } else if list {
                let sessions = response
                    .as_array()
                    .ok_or("invalid session list from service")?;
                if sessions.is_empty() {
                    writeln!(out, "No sessions available.")?;
                    return Ok(());
                }
                let mut table = Table::new();
                let width = terminal_size::terminal_size()
                    .map(|(w, _)| w.0)
                    .unwrap_or(100);
                table
                    .load_style(UTF8_HORIZONTAL_ONLY)
                    .set_content_arrangement(ContentArrangement::Dynamic)
                    .set_width(width)
                    .set_header(["ID", "Label", "Status", "Controller"]);
                for session in sessions {
                    table.add_row(["id", "label", "status", "controller"].map(|key| {
                        session[key]
                            .as_str()
                            .unwrap_or("—")
                            .replace(char::is_control, " ")
                    }));
                }
                write!(out, "{table}")?;
            } else {
                serde_json::to_writer_pretty(&mut out, &response)?;
            }
            writeln!(out)?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let agent = env::var("AGENT")
        .is_ok_and(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
    let width = terminal_size::terminal_size()
        .map(|(w, _)| usize::from(w.0))
        .unwrap_or(100);
    let parsed = Cli::command()
        .term_width(if agent { 0 } else { width })
        .try_get_matches()
        .and_then(|m| Cli::from_arg_matches(&m));
    let cli = match parsed {
        Ok(cli) => cli,
        Err(e) => {
            if agent && e.kind() == clap::error::ErrorKind::DisplayHelp {
                println!(
                    "ALERT: Agents must read `AGENT=1 agent-browser-sessions skill` before using this tool."
                );
            }
            e.exit()
        }
    };
    match run(cli, agent) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ERR: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_skill_documents_commands_and_options() {
        let skill = include_str!("../../../skills/agent-browser-sessions/SKILL.md");
        let mut frontmatter = skill.lines();
        assert_eq!(frontmatter.next(), Some("---"));
        assert_eq!(frontmatter.next(), Some("name: agent-browser-sessions"));
        let cli = Cli::command();
        for command in cli.get_subcommands() {
            assert!(skill.contains(command.get_name()), "{}", command.get_name());
            for option in command.get_arguments().filter_map(|arg| arg.get_long()) {
                assert!(skill.contains(&format!("--{option}")), "missing --{option}");
            }
        }
    }
}
mod mcp;
