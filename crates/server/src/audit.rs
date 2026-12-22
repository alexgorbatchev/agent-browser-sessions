use crate::{
    access::{Error, Result, bad},
    session::now,
    store::Shared,
};
use axum::{
    Json, RequestExt,
    extract::{MatchedPath, Path as RoutePath, Query, Request, State},
    http::{HeaderMap, Method, StatusCode},
    middleware::Next,
    response::Response,
};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Clone, Copy)]
struct Operation {
    code: &'static str,
    summary: &'static str,
    category: &'static str,
    repeat: bool,
}

impl Operation {
    fn route(path: &str, method: &Method) -> Option<Self> {
        let (code, summary, category, repeat) = match (path, method) {
            ("/api/whoami", &Method::GET) => {
                ("authenticate", "Verify access credential", "access", false)
            }
            ("/api/sessions", &Method::GET) => ("list", "List sessions", "session", true),
            ("/api/sessions", &Method::POST) => ("create", "Create session", "session", false),
            ("/api/provision", &Method::POST) => {
                ("provision", "Provision session", "session", false)
            }
            ("/api/sessions/{id}", &Method::PUT | &Method::PATCH) => {
                ("edit_session", "Edit session settings", "session", false)
            }
            ("/api/sessions/{id}/lifecycle", &Method::POST) => {
                ("lifecycle", "Change session status", "session", false)
            }
            ("/api/sessions/{id}", &Method::GET) => {
                ("read", "Read session status", "session", true)
            }
            ("/api/sessions/{id}/schedule", &Method::POST) => (
                "enable_checks",
                "Verify and enable sign-in checks",
                "session",
                false,
            ),
            ("/api/sessions/{id}/schedule/disable", &Method::POST) => {
                ("disable_checks", "Pause sign-in checks", "session", false)
            }
            ("/api/sessions/{id}/programmatic", &Method::PUT) => (
                "set_programmatic",
                "Change programmatic access setting",
                "session",
                false,
            ),
            ("/api/sessions/{id}/acquire", &Method::POST) => {
                ("acquire", "Acquire agent control", "access", false)
            }
            ("/api/sessions/{id}/takeover", &Method::POST) => {
                ("takeover", "Take private control", "access", false)
            }
            ("/api/sessions/{id}/renew", &Method::POST) => {
                ("renew", "Renew control lease", "access", false)
            }
            ("/api/sessions/{id}/release", &Method::POST) => {
                ("release", "Release control", "access", false)
            }
            ("/api/sessions/{id}/abandon", &Method::POST) => {
                ("abandon", "Abandon private control", "access", false)
            }
            ("/api/sessions/{id}/action", &Method::POST) => {
                ("browser_action", "Browser action", "access", false)
            }
            ("/api/sessions/{id}/visual", &Method::POST) => {
                ("visual_action", "Visual browser action", "access", false)
            }
            ("/api/sessions/{id}/programmatic", &Method::POST) => (
                "programmatic_action",
                "Programmatic browser action",
                "access",
                false,
            ),
            ("/api/sessions/{id}/thumbnail", &Method::GET) => {
                ("thumbnail", "Request session thumbnail", "access", true)
            }
            ("/api/sessions/{id}/watch", &Method::GET) => (
                "watch_frame",
                "Request read-only browser frame",
                "access",
                true,
            ),
            ("/api/sessions/{id}/frame", &Method::GET) => (
                "lease_frame",
                "Request lease-bound browser frame",
                "access",
                false,
            ),
            ("/watch/{id}/ticket", &Method::POST) => {
                ("watch", "Request read-only viewer access", "access", true)
            }
            ("/desktop/{id}/mobile", &Method::GET) => (
                "private_viewer",
                "Connect to mobile viewer",
                "access",
                false,
            ),
            ("/desktop/{id}/{*asset}", &Method::GET) => (
                "private_viewer",
                "Connect to private viewer",
                "access",
                false,
            ),
            ("/watch/{id}/{*asset}", &Method::GET) => (
                "read_only_viewer",
                "Connect to read-only viewer",
                "access",
                false,
            ),
            _ => return None,
        };
        Some(Self {
            code,
            summary,
            category,
            repeat,
        })
    }
}

#[derive(Default)]
struct Details {
    session_id: Option<String>,
    actor: Option<(String, bool)>,
    detail: Option<&'static str>,
}

#[derive(Clone, Default)]
pub struct EventContext(Arc<Mutex<Details>>);

impl EventContext {
    pub fn session(&self, id: &str) {
        if valid_id(id) {
            self.0.lock().unwrap().session_id = Some(id.to_owned());
        }
    }

    pub fn actor(&self, name: &str, operator: bool) {
        self.0.lock().unwrap().actor = Some((name.to_owned(), operator));
    }

    pub fn detail(&self, detail: &'static str) {
        self.0.lock().unwrap().detail = Some(detail);
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

#[derive(Serialize)]
struct Event {
    timestamp: u64,
    last_timestamp: u64,
    count: u64,
    session_id: Option<String>,
    actor: Option<String>,
    actor_role: Option<&'static str>,
    source: &'static str,
    category: &'static str,
    action: &'static str,
    summary: &'static str,
    detail: Option<&'static str>,
    outcome: &'static str,
    status: Option<u16>,
    reason: Option<&'static str>,
    duration_ms: u64,
}

impl Event {
    fn broker(id: &str, timestamp: u64, action: &'static str, summary: &'static str) -> Self {
        Self {
            timestamp,
            last_timestamp: timestamp,
            count: 1,
            session_id: Some(id.to_owned()),
            actor: Some("Broker".into()),
            actor_role: None,
            source: "broker",
            category: "sign_in",
            action,
            summary,
            detail: None,
            outcome: "succeeded",
            status: None,
            reason: None,
            duration_ms: 0,
        }
    }
}

fn outcome(status: StatusCode) -> &'static str {
    match status {
        StatusCode::UNAUTHORIZED
        | StatusCode::FORBIDDEN
        | StatusCode::NOT_FOUND
        | StatusCode::LOCKED => "denied",
        status if status.is_success() || status == StatusCode::SWITCHING_PROTOCOLS => "succeeded",
        _ => "failed",
    }
}

pub async fn record(State(st): State<Shared>, mut request: Request, next: Next) -> Response {
    let matched = request
        .extensions()
        .get::<MatchedPath>()
        .map_or("", MatchedPath::as_str);
    let gateway = matched.starts_with("/sign-in/");
    let matched = matched.strip_prefix("/sign-in").unwrap_or(matched);
    let method = if request.method() == Method::HEAD {
        &Method::GET
    } else {
        request.method()
    };
    let Some(op) = Operation::route(matched, method) else {
        return next.run(request).await;
    };
    if op.code.ends_with("_viewer")
        && !request.uri().path().ends_with("/api/websockets")
        && !request.uri().path().ends_with("/mobile")
    {
        return next.run(request).await;
    }
    let session_id = request
        .extract_parts::<RoutePath<HashMap<String, String>>>()
        .await
        .ok()
        .and_then(|RoutePath(mut params)| params.remove("id"))
        .filter(|id| valid_id(id));
    let delegated = matches!(
        op.code,
        "lease_frame" | "private_viewer" | "read_only_viewer"
    );
    let context = EventContext::default();
    if !gateway
        && !delegated
        && let Ok(p) = st.access.auth(request.headers())
    {
        context.actor(&p.name, p.operator);
    }
    request.extensions_mut().insert(context.clone());
    let started = Instant::now();
    let response = next.run(request).await;
    let status = response.status();
    let Details {
        session_id: body_id,
        actor,
        detail,
    } = std::mem::take(&mut *context.0.lock().unwrap());
    let (actor, operator) = match actor {
        Some((name, operator)) => (Some(name), Some(operator)),
        None => (None, None),
    };
    // Invalid credentials cannot attach arbitrary identifiers or payload metadata to the log.
    let known = actor.is_some();
    let time = now();
    let event = Event {
        timestamp: time,
        last_timestamp: time,
        count: 1,
        session_id: if known { body_id.or(session_id) } else { None },
        actor,
        actor_role: operator.map(|yes| if yes { "operator" } else { "agent" }),
        source: if gateway {
            "gateway"
        } else if delegated {
            "viewer"
        } else {
            "bearer"
        },
        category: op.category,
        action: op.code,
        summary: op.summary,
        detail: if known { detail } else { None },
        outcome: outcome(status),
        status: Some(status.as_u16()),
        reason: response
            .extensions()
            .get::<FailureReason>()
            .map(|reason| reason.0)
            .or_else(|| {
                (!status.is_success() && status != StatusCode::SWITCHING_PROTOCOLS)
                    .then(|| status.canonical_reason())
                    .flatten()
            }),
        duration_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
    };
    let repeat = !known || (op.repeat && status.is_success());
    st.audit.append(event, repeat).await;
    response
}

// Only static service messages are eligible. Runtime browser errors may contain page data.
#[derive(Clone)]
pub struct FailureReason(pub &'static str);

pub struct Audit(Arc<tokio::sync::Mutex<Connection>>);

// Exclude overview polling, ticket issuance/renewal, and attempts without browser access.
const BROWSER_ACCESS: &str = "
    category = 'access'
    AND json_extract(entry, '$.outcome') = 'succeeded'
    AND json_extract(entry, '$.status') != 204
    AND json_extract(entry, '$.action') IN (
        'acquire', 'takeover', 'release', 'abandon',
        'browser_action', 'visual_action', 'programmatic_action',
        'watch_frame', 'lease_frame', 'private_viewer', 'read_only_viewer'
    )";

impl Audit {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS events (
                id INTEGER PRIMARY KEY,
                session_id TEXT,
                actor TEXT,
                category TEXT NOT NULL,
                bucket INTEGER,
                dedup TEXT,
                entry TEXT NOT NULL,
                UNIQUE(bucket, dedup)
             );
             CREATE INDEX IF NOT EXISTS events_session ON events(session_id, id);
             CREATE INDEX IF NOT EXISTS events_category ON events(category, id);",
        )?;
        db.execute_batch(&format!(
            "CREATE INDEX IF NOT EXISTS events_browser_access
             ON events(session_id, json_extract(entry, '$.last_timestamp') DESC)
             WHERE {BROWSER_ACCESS}"
        ))?;
        Ok(Self(Arc::new(tokio::sync::Mutex::new(db))))
    }

    pub async fn last_accessed(&self, ids: Vec<String>) -> anyhow::Result<HashMap<String, i64>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let db = self.0.clone().lock_owned().await;
        let timestamps = tokio::task::spawn_blocking(move || -> rusqlite::Result<_> {
            let mut statement = db.prepare_cached(&format!(
                "SELECT json_extract(entry, '$.last_timestamp') AS accessed
                 FROM events WHERE session_id = ? AND {BROWSER_ACCESS}
                 ORDER BY accessed DESC LIMIT 1"
            ))?;
            let mut timestamps = HashMap::new();
            for id in ids {
                let timestamp = statement.query_row([&id], |row| row.get(0)).optional()?;
                if let Some(timestamp) = timestamp {
                    timestamps.insert(id, timestamp);
                }
            }
            Ok(timestamps)
        })
        .await??;
        Ok(timestamps)
    }

    pub async fn browser_event(&self, id: &str, summary: &'static str) {
        self.append(
            Event::broker(id, now(), "browser_lifecycle", summary),
            false,
        )
        .await;
    }

    pub async fn sign_in_check(
        &self,
        id: &str,
        timestamp: u64,
        recovery: bool,
        outcome: &'static str,
        detail: &'static str,
        duration: std::time::Duration,
    ) {
        let summary = if recovery {
            "Check after private control"
        } else {
            "Scheduled sign-in check"
        };
        self.append(
            Event {
                detail: Some(detail),
                outcome,
                source: "scheduler",
                duration_ms: duration.as_millis().try_into().unwrap_or(u64::MAX),
                ..Event::broker(id, timestamp, "sign_in_check", summary)
            },
            false,
        )
        .await;
    }

    async fn append(&self, event: Event, repeat: bool) {
        let db = self.0.clone().lock_owned().await;
        let result = tokio::task::spawn_blocking(move || {
            let bucket = repeat.then_some((event.timestamp / 60) as i64);
            let dedup = repeat.then(|| {
                serde_json::json!([
                    event.session_id,
                    event.actor,
                    event.source,
                    event.action,
                    event.status,
                    event.reason
                ])
                .to_string()
            });
            let entry = serde_json::to_string(&event).expect("audit events are JSON-serializable");
            let result = db.execute(
                "INSERT INTO events (session_id, actor, category, bucket, dedup, entry)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(bucket, dedup) DO UPDATE SET entry = json_set(
                    events.entry,
                    '$.count', json_extract(events.entry, '$.count') + 1,
                    '$.last_timestamp', json_extract(excluded.entry, '$.timestamp'),
                    '$.duration_ms', json_extract(excluded.entry, '$.duration_ms')
                 )",
                params![
                    event.session_id,
                    event.actor,
                    event.category,
                    bucket,
                    dedup,
                    entry
                ],
            );
            if let Err(err) = result {
                eprintln!("Could not persist audit event ({err}): {entry}");
            }
        })
        .await;
        if let Err(err) = result {
            eprintln!("Audit writer interrupted: {err}");
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filters {
    session_id: Option<String>,
    category: Option<Category>,
    before: Option<i64>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Category {
    Session,
    Access,
    SignIn,
}

#[derive(Serialize)]
pub struct Page {
    events: Vec<serde_json::Value>,
    next_before: Option<i64>,
}

pub async fn list(
    State(st): State<Shared>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
) -> Result<Json<Page>> {
    let p = st.access.auth(&headers)?;
    let limit = filters.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return Err(bad("audit limit must be between 1 and 200"));
    }
    if filters.before.is_some_and(|id| id <= 0)
        || filters
            .session_id
            .as_deref()
            .is_some_and(|id| !valid_id(id))
    {
        return Err(bad("invalid audit cursor or session identifier"));
    }
    let scope = if p.operator {
        None
    } else {
        let sessions = st.sessions.read().await;
        if filters.session_id.as_deref().is_some_and(|id| {
            !sessions
                .get(id)
                .is_some_and(|entry| p.allowed(id, entry.owner.as_deref()))
        }) {
            return Err(Error::new(StatusCode::NOT_FOUND, "profile unavailable"));
        }
        filters.session_id.is_none().then(|| {
            serde_json::json!(
                sessions
                    .iter()
                    .filter(|(id, entry)| p.allowed(id, entry.owner.as_deref()))
                    .map(|(id, _)| id)
                    .collect::<Vec<_>>()
            )
            .to_string()
        })
    };
    let actor = p.name.clone();
    let db = st.audit.0.clone().lock_owned().await;
    let page = tokio::task::spawn_blocking(move || -> anyhow::Result<Page> {
        let mut sql = String::from("SELECT id, entry FROM events WHERE id < ?");
        let mut bindings = vec![Value::from(filters.before.unwrap_or(i64::MAX))];
        if let Some(session_id) = filters.session_id {
            sql.push_str(" AND session_id = ?");
            bindings.push(session_id.into());
        }
        if let Some(category) = filters.category {
            match category {
                Category::Session => sql.push_str(" AND category = 'session'"),
                Category::Access => sql.push_str(" AND category = 'access'"),
                Category::SignIn => sql.push_str(
                    " AND (category = 'sign_in'
                        OR json_extract(entry, '$.action') IN ('takeover', 'abandon', 'enable_checks', 'disable_checks', 'edit_session', 'lifecycle')
                        OR (json_extract(entry, '$.action') = 'release' AND json_extract(entry, '$.actor_role') = 'operator')
                        OR json_extract(entry, '$.detail') IN ('Request private sign-in', 'Read page with signed-in element'))"
                ),
            }
        }
        if let Some(scope) = scope {
            sql.push_str(
                " AND (session_id IN (SELECT value FROM json_each(?))
                        OR (session_id IS NULL AND actor = ?))",
            );
            bindings.extend([scope.into(), actor.into()]);
        }
        sql.push_str(" ORDER BY id DESC LIMIT ?");
        bindings.push(((limit + 1) as i64).into());
        let mut stmt = db.prepare_cached(&sql)?;
        let mut rows = stmt.query(params_from_iter(bindings))?;
        let mut events = Vec::new();
        let mut last = None;
        let mut next_before = None;
        while let Some(row) = rows.next()? {
            if events.len() == limit {
                next_before = last;
                break;
            }
            let id = row.get::<_, i64>(0)?;
            let entry = row.get::<_, String>(1)?;
            let mut entry: serde_json::Value = serde_json::from_str(&entry)?;
            entry["id"] = id.into();
            events.push(entry);
            last = Some(id);
        }
        Ok(Page {
            events,
            next_before,
        })
    })
    .await
    .ok()
    .and_then(|result| result.ok())
    .ok_or_else(|| {
        Error::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not read audit history",
        )
    })?;
    Ok(Json(page))
}
