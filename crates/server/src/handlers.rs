use crate::{
    access::{Error, OPERATOR, Result, bad, bad_detail, busy, fail, private},
    audit::EventContext,
    browser::{
        Browser, CHECK_READY_WAIT, DEFAULT_ACTION_WAIT_MS, DEFAULT_EVAL_TIMEOUT_MS,
        DEFAULT_WAIT_MS, ElementError, EvalError, GUEST_CHECK_WAIT, MAX_ACTION_WAIT_MS,
        MAX_EVAL_TIMEOUT_MS, MAX_WAIT_MS,
    },
    desktop,
    egress::website,
    session::{Lease, Profile, Receipt, Session, View, WATCH_TTL, now},
    store::{Shared, lease_header},
};
use axum::{
    Extension, Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub async fn who(State(st): State<Shared>, h: HeaderMap) -> Result<Json<Value>> {
    let p = st.access.auth(&h)?;
    Ok(Json(
        json!({"name":p.name,"role":if p.operator{"operator"}else{"agent"},"allow_input":p.allow_input,"allow_visual_input":p.allow_visual_input,"allow_eval":p.allow_eval}),
    ))
}
#[derive(Serialize)]
pub struct ListItem {
    #[serde(flatten)]
    session: View,
    last_accessed: Option<i64>,
}

pub async fn list(State(st): State<Shared>, h: HeaderMap) -> Result<Json<Vec<ListItem>>> {
    let p = st.access.auth(&h)?;
    let profiles: Vec<_> = st
        .sessions
        .read()
        .await
        .iter()
        .filter(|(id, entry)| p.allowed(id, entry.owner.as_deref()))
        .map(|(_, entry)| entry.session.clone())
        .collect();
    let views = futures_util::future::join_all(
        profiles
            .into_iter()
            .map(|s| async move { s.lock().await.view() }),
    )
    .await;
    let ids = views.iter().map(|view| view.profile.id.clone()).collect();
    let accessed = st.audit.last_accessed(ids).await.unwrap_or_else(|error| {
        eprintln!("Could not read session access timestamps: {error}");
        Default::default()
    });
    Ok(Json(
        views
            .into_iter()
            .map(|session| ListItem {
                last_accessed: accessed.get(&session.profile.id).copied(),
                session,
            })
            .collect(),
    ))
}
pub async fn create(
    State(st): State<Shared>,
    h: HeaderMap,
    Extension(event): Extension<EventContext>,
    Json(p): Json<Profile>,
) -> Result<(StatusCode, Json<View>)> {
    st.access.auth(&h)?.require_operator()?;
    event.session(&p.id);
    let (_, profile) = st.create(p, None).await?;
    Ok((StatusCode::CREATED, Json(profile)))
}
pub async fn provision(
    State(st): State<Shared>,
    h: HeaderMap,
    Extension(event): Extension<EventContext>,
    Json(profile): Json<Profile>,
) -> Result<(StatusCode, Json<Value>)> {
    let p = st.access.auth(&h)?;
    p.require_provision()?;
    event.session(&profile.id);
    if profile.refresh_seconds != 0
        || !profile.ready_selector.is_empty()
        || profile.check_url.is_some()
    {
        return Err(bad("verify scheduled checks after private sign-in"));
    }
    let (created, profile) = st.create(profile, Some(p)).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        event.detail("Resumed existing session");
        StatusCode::OK
    };
    Ok((status, Json(with_sign_in_url(&st, &profile)?)))
}

fn element_error(err: ElementError) -> Error {
    match err {
        ElementError::WrongOrigin => bad("element action must stay on the profile's origin"),
        ElementError::NotFound => bad("selector not found on the approved site"),
        ElementError::NotClickable => bad("element is not clickable on the approved site"),
        ElementError::NotEditable => bad("expected an editable text field on the approved site"),
        ElementError::WaitTimeout => Error::new(
            StatusCode::REQUEST_TIMEOUT,
            "timed out waiting for page condition",
        ),
    }
}

fn eval_error(err: EvalError) -> Error {
    match err {
        EvalError::WrongOrigin => bad("evaluation must stay on the profile's origin"),
        EvalError::Unserializable => bad("evaluation result must be JSON-serializable"),
        EvalError::TooLarge => bad("evaluation result exceeds 256 KiB limit"),
        EvalError::Exception(msg) => bad_detail(msg),
    }
}

fn bounded_ms(value: Option<u64>, default: u64, max: u64, msg: &'static str) -> Result<u64> {
    let ms = value.unwrap_or(default);
    if ms == 0 || ms > max {
        return Err(bad(msg));
    }
    Ok(ms)
}
fn frame_url(st: &Shared, id: &str) -> Option<String> {
    let mut link = st.sign_in_base.as_ref()?.clone();
    link.set_path(&format!("/api/sessions/{id}/frame"));
    Some(link.into())
}
fn with_sign_in_url(st: &Shared, view: &View) -> Result<Value> {
    let mut output = serde_json::to_value(view).map_err(|_| fail())?;
    if let Some(base) = &st.sign_in_base
        && !view.paused
        && !view.archived
    {
        let mut link = base.clone();
        link.set_path(&format!("/sign-in/{}", view.profile.id));
        output["sign_in_url"] = link.as_str().into();
    }
    Ok(output)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckSetup {
    url: String,
    ready_selector: String,
}

pub async fn setup_check(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(check): Json<CheckSetup>,
) -> Result<Json<View>> {
    const DEFAULT_CHECK_INTERVAL: u64 = 15 * 60;
    let p = st.access.auth(&h)?;
    let mut session = st.get(&h, &id).await?;
    p.require_management(session.record.provisioned_by.as_deref())?;
    let lease_id = lease_header(&h)?;
    if session.lease(&p.name, lease_id)?.human {
        return Err(private());
    }
    let profile = Profile {
        check_url: Some(check.url),
        ready_selector: check.ready_selector,
        refresh_seconds: DEFAULT_CHECK_INTERVAL,
        ..session.profile.clone()
    };
    profile.validate()?;
    let _verification = st.schedule_verifications.try_acquire().map_err(|_| {
        Error::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "check verification is busy, retry shortly",
        )
    })?;
    let browser = session.browser.as_ref().ok_or_else(fail)?;
    browser.navigate(profile.check_url()).await?;
    let page = browser
        .wait_for_page(&profile.ready_selector, CHECK_READY_WAIT)
        .await?;
    ensure_page(&session, &page)?;
    if !page.ready {
        return Err(bad("selector is missing in the signed-in browser"));
    }
    let directory = tempfile::Builder::new()
        .prefix("sessions-check-")
        .tempdir()
        .map_err(|_| fail())?;
    let guest = Browser::launch(directory.path(), st.proxy).await?;
    let result = async {
        guest.navigate(profile.check_url()).await?;
        guest
            .wait_for_page(&profile.ready_selector, GUEST_CHECK_WAIT)
            .await
    }
    .await;
    guest.close().await;
    let guest_page = result?;
    if guest_page.url.starts_with("chrome-error:") || guest_page.url == "about:blank" {
        return Err(fail());
    }
    if guest_page.ready {
        return Err(bad("selector is also visible in the signed-out browser"));
    }
    let page = session
        .browser
        .as_ref()
        .ok_or_else(fail)?
        .page(&profile.ready_selector)
        .await?;
    ensure_page(&session, &page)?;
    session.lease(&p.name, lease_id)?;
    if !page.ready {
        return Err(bad("selector is missing in the signed-in browser"));
    }
    let previous = std::mem::replace(&mut session.profile, profile);
    let record = session.record.clone();
    session.record.check_verified = true;
    // A verified selector is the sign-in signal, so it also settles a pending sign-in.
    session.record.needs_sign_in = false;
    session.record.recheck_after_control = false;
    session.record.notification = None;
    session.record.checked(now());
    session.record.last_synced = session.record.last_checked;
    session.record.last_refreshed = session.record.last_checked;
    session.record.last_check_result = Some("verified".into());
    session.record.error = false;
    if let Err(error) = st.save(&session).await {
        session.profile = previous;
        session.record = record;
        return Err(error);
    }
    session.invalidate_thumb();
    Ok(Json(session.view()))
}

pub async fn disable_check(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<View>> {
    let p = st.access.auth(&h)?;
    let mut session = st.get(&h, &id).await?;
    p.require_management(session.record.provisioned_by.as_deref())?;
    session.expire();
    if session.lease.is_some() {
        return Err(busy());
    }
    let previous = session.profile.refresh_seconds;
    session.profile.refresh_seconds = 0;
    if let Err(error) = st.save(&session).await {
        session.profile.refresh_seconds = previous;
        return Err(error);
    }
    Ok(Json(session.view()))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    label: String,
    url: String,
    check_url: Option<String>,
    refresh_seconds: u64,
    ready_selector: String,
}

pub async fn edit_session(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Extension(event): Extension<EventContext>,
    method: Method,
    Json(mut fields): Json<serde_json::Map<String, Value>>,
) -> Result<Json<View>> {
    st.access.auth(&h)?.require_operator()?;
    let mut session = st.get_any(&h, &id).await?;
    if session.record.archived {
        return Err(Error::new(
            StatusCode::LOCKED,
            "restore the session before editing it",
        ));
    }
    session.expire();
    if session.lease.is_some() {
        return Err(busy());
    }
    if method == Method::PATCH {
        if fields.is_empty() {
            return Err(bad("provide at least one session setting"));
        }
        // Merge under the same lock as the write so unrelated edits cannot overwrite each other.
        let current = &session.profile;
        fields
            .entry("label")
            .or_insert_with(|| json!(current.label));
        fields.entry("url").or_insert_with(|| json!(current.url));
        fields
            .entry("check_url")
            .or_insert_with(|| json!(current.check_url));
        fields
            .entry("ready_selector")
            .or_insert_with(|| json!(current.ready_selector));
        fields
            .entry("refresh_seconds")
            .or_insert_with(|| json!(current.refresh_seconds));
    }
    let settings: Settings = serde_json::from_value(Value::Object(fields))
        .map_err(|_| Error::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid session settings"))?;
    let profile = Profile {
        label: settings.label,
        url: settings.url,
        check_url: settings.check_url,
        ready_selector: settings.ready_selector,
        refresh_seconds: settings.refresh_seconds,
        ..session.profile.clone()
    };
    profile.validate()?;
    if profile.origin() != session.profile.origin() {
        return Err(bad("starting page must stay on the original site and port"));
    }
    let changed = profile.check_url() != session.profile.check_url()
        || profile.ready_selector != session.profile.ready_selector;
    let previous = std::mem::replace(&mut session.profile, profile);
    let record = session.record.clone();
    if changed {
        session.record.check_verified = false;
        session.record.recheck_after_control = false;
        session.record.last_checked = None;
        session.record.last_synced = None;
        session.record.last_check_result = None;
        session.record.error = false;
        event.detail("Changed sign-in check target");
    } else if previous.refresh_seconds != session.profile.refresh_seconds {
        event.detail(if session.profile.refresh_seconds == 0 {
            "Paused sign-in checks"
        } else {
            "Changed sign-in check schedule"
        });
    }
    if let Err(error) = st.save(&session).await {
        session.profile = previous;
        session.record = record;
        return Err(error);
    }
    Ok(Json(session.view()))
}

pub async fn get_profile(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let view = st.get_any(&h, &id).await?.view();
    Ok(Json(with_sign_in_url(&st, &view)?))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    Pause,
    Resume,
    Archive,
    Restore,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lifecycle {
    action: Change,
}

pub async fn lifecycle(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Extension(event): Extension<EventContext>,
    Json(change): Json<Lifecycle>,
) -> Result<Json<View>> {
    use Change::*;
    event.detail(match change.action {
        Pause => "Pause session",
        Resume => "Resume session",
        Archive => "Archive session",
        Restore => "Restore session",
    });
    st.access.auth(&h)?.require_operator()?;
    let mut session = st.get_any(&h, &id).await?;
    session.expire();
    if session.lease.is_some() {
        return Err(busy());
    }
    let previous = session.record.clone();
    match change.action {
        Pause | Resume if previous.archived => {
            return Err(Error::new(StatusCode::LOCKED, "restore the session first"));
        }
        Pause => session.record.paused = true,
        Resume => session.record.paused = false,
        Archive => session.record.archived = true,
        Restore => session.record.archived = false,
    }
    if previous.paused == session.record.paused && previous.archived == session.record.archived {
        event.detail("Session status already matched");
        return Ok(Json(session.view()));
    }
    // Keep the previous observation in history until we can check the reopened browser.
    if !session.record.stopped() {
        session.record.check_after_resume = !session.profile.ready_selector.is_empty();
    }
    if let Err(error) = st.save(&session).await {
        session.record = previous;
        return Err(error);
    }
    if session.record.stopped() {
        let reason = if session.record.archived {
            "Browser closed when session was archived"
        } else {
            "Browser closed when session was paused"
        };
        close_browser(&st, &mut session, reason).await;
    }
    Ok(Json(session.view()))
}

async fn close_browser(st: &Shared, session: &mut Session, reason: &'static str) {
    session.invalidate_thumb();
    session.stop_watchers(false).await;
    session.opened_at = None;
    if let Some(browser) = session.browser.take() {
        browser.close().await;
        st.audit.browser_event(&session.profile.id, reason).await;
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcquireOptions {
    #[serde(default)]
    force: bool,
}

pub async fn acquire(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Extension(event): Extension<EventContext>,
    body: Option<Json<AcquireOptions>>,
) -> Result<Json<Receipt>> {
    let force = body.is_some_and(|Json(opts)| opts.force);
    if force {
        event.detail("Same-grant reclaim requested");
    }
    claim(&st, &h, &id, false, force).await
}
pub async fn takeover(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    let receipt = claim(&st, &h, &id, true, false).await?;
    Ok((
        [(header::SET_COOKIE, desktop::cookie(&id, &receipt.lease_id)?)],
        receipt,
    )
        .into_response())
}

async fn claim(
    st: &Shared,
    h: &HeaderMap,
    id: &str,
    human: bool,
    force: bool,
) -> Result<Json<Receipt>> {
    let p = st.access.auth(h)?;
    if human {
        p.require_operator()?
    }
    let mut s = st.get(h, id).await?;
    s.expire();
    if let Some(existing) = &s.lease {
        let same_agent = !human && force && !existing.human && existing.user == p.name;
        if (existing.human || !human) && !same_agent {
            return Err(busy());
        }
    }
    // A pending sign-in does not lock agents out: they decide what to do with the
    // session, and only the selector check or the operator settles its state.
    // Closing the old controller is immediate: each browser command requires the
    // live lease, and the session mutex spans the actual driver operation.
    if human {
        let was_verified = !s.record.needs_sign_in
            && s.record.check_verified
            && !s.profile.ready_selector.is_empty();
        s.stop_watchers(false).await;
        s.lease = None;
        s.invalidate_thumb();
        s.record.needs_sign_in = true;
        s.record.recheck_after_control = was_verified;
        st.save(&s).await?;
    }
    let selector = s.profile.ready_selector.clone();
    let browser = s.open(st).await?;
    browser.ensure_desktop_viewport().await;
    if !human {
        // An agent may take a browser that a redirect left elsewhere and navigate
        // it back; its actions stay confined to the profile's origin.
        ensure_reachable(&browser.page(&selector).await?)?;
    }
    let lease = Lease::new(&p.name, human);
    let receipt = lease.receipt(frame_url(st, id));
    s.lease = Some(lease);
    Ok(Json(receipt))
}
pub async fn renew(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    let p = st.access.auth(&h)?;
    let mut s = st.get(&h, &id).await?;
    let lease = s.lease(&p.name, lease_header(&h)?)?;
    lease.renew();
    let human = lease.human;
    let receipt = lease.receipt(frame_url(&st, &id));
    if human {
        Ok((
            [(header::SET_COOKIE, desktop::cookie(&id, &receipt.lease_id)?)],
            Json(receipt),
        )
            .into_response())
    } else {
        Ok(Json(receipt).into_response())
    }
}
pub async fn release(
    State(st): State<Shared>,
    Extension(event): Extension<EventContext>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<View>> {
    let p = st.access.auth(&h)?;
    let mut s = st.get(&h, &id).await?;
    let human = s.lease(&p.name, lease_header(&h)?)?.human;
    if human {
        if let Some(mut desktop) = s.lease.as_mut().and_then(|lease| lease.desktop.take()) {
            desktop.stop().await;
        }
        let url = s.profile.check_url().to_owned();
        let sel = s.profile.ready_selector.clone();
        let b = s.browser.as_ref().ok_or_else(fail)?;
        b.ensure_desktop_viewport().await;
        // Operator relinquishes private mode explicitly. Always re-open the configured
        // starting page before restoring observers or agent access. Without a
        // configured selector the operator's word is the only sign-in signal.
        b.navigate(&url).await?;
        if !sel.is_empty() {
            let page = b.wait_for_page(&sel, CHECK_READY_WAIT).await?;
            ensure_reachable(&page)?;
            if !s.on_site(&page) || !page.ready {
                return Err(Error::new(
                    StatusCode::LOCKED,
                    "the configured selector is not visible on the check page",
                ));
            }
        }
        s.record.needs_sign_in = false;
        s.record.recheck_after_control = false;
        s.record.notification = None;
        s.record.error = false;
        let ts = now();
        s.record.checked(ts);
        s.record.last_refreshed = Some(ts);
        if s.profile.ready_selector.is_empty() {
            event.detail("Private handoff without a selector");
            s.record.last_check_result = Some("handoff_unverified".into());
        } else if s.record.check_verified {
            event.detail("Private handoff verified");
            s.record.last_synced = Some(ts);
            s.record.last_check_result = Some("verified".into());
        } else {
            event.detail("Private handoff matched an unverified selector");
            s.record.last_synced = Some(ts);
            s.record.last_check_result = Some("unverified_selector".into());
        }
        st.save(&s).await?;
        if let Some(b) = s.browser.as_ref()
            && let Ok(bytes) = b.screenshot(true).await
        {
            let bytes = Bytes::from(bytes);
            let captured = st.save_thumbnail(&s.profile.id, &bytes).await;
            s.set_thumb(captured, bytes);
        }
    } else {
        s.invalidate_thumb();
    }
    s.lease = None;
    Ok(Json(s.view()))
}
pub async fn abandon(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<View>> {
    let p = st.access.auth(&h)?;
    p.require_operator()?;
    let mut s = st.get(&h, &id).await?;
    if !s.lease(&p.name, lease_header(&h)?)?.human {
        return Err(bad("operator takeover required"));
    }
    s.record.needs_sign_in = true;
    s.stop_watchers(true).await;
    s.invalidate_thumb();
    if let Some(browser) = s.browser.as_ref() {
        browser.ensure_desktop_viewport().await;
    }
    st.save(&s).await?;
    s.lease = None;
    Ok(Json(s.view()))
}
fn ensure_reachable(page: &crate::browser::Page) -> Result<()> {
    if page.url.starts_with("chrome-error:") || page.url == "about:blank" {
        return Err(fail());
    }
    Ok(())
}
/// Confines agent access to the profile's origin. Page content never changes the
/// sign-in state; only the configured selector check and explicit requests do.
fn ensure_page(s: &Session, page: &crate::browser::Page) -> Result<()> {
    ensure_reachable(page)?;
    if !s.on_site(page) {
        return Err(bad("the page is outside the profile's origin"));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Navigate {
        url: String,
        #[serde(default)]
        wait_selector: Option<String>,
        #[serde(default)]
        wait_text: Option<String>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    Click {
        selector: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    Fill {
        selector: String,
        text: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    Wait {
        #[serde(default)]
        selector: Option<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    Eval {
        script: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    Read,
    CheckCandidates,
    Challenge,
    Pointer {
        x: i32,
        y: i32,
    },
    Text {
        text: String,
    },
    Key {
        key: String,
    },
    Scroll {
        #[serde(default)]
        x: i32,
        #[serde(default)]
        y: i32,
        #[serde(default)]
        selector: Option<String>,
    },
}
pub async fn action(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Extension(event): Extension<EventContext>,
    Json(cmd): Json<Action>,
) -> Result<Json<Value>> {
    event.detail(match &cmd {
        Action::Navigate { .. } => "Navigate",
        Action::Click { .. } => "Click element",
        Action::Fill { .. } => "Fill field",
        Action::Wait { .. } => "Wait for page condition",
        Action::Eval { .. } => "Evaluate JavaScript",
        Action::Read => "Read page",
        Action::CheckCandidates => "Find sign-in markers",
        Action::Challenge => "Request private sign-in",
        Action::Pointer { .. } => "Send pointer input",
        Action::Text { .. } => "Type text",
        Action::Key { .. } => "Press key",
        Action::Scroll { .. } => "Scroll page",
    });
    let p = st.access.auth(&h)?;
    let mut s = st.get(&h, &id).await?;
    let human = s.lease(&p.name, lease_header(&h)?)?.human;
    if !human
        && !p.allow_input
        && matches!(
            cmd,
            Action::Click { .. } | Action::Fill { .. } | Action::Scroll { .. }
        )
    {
        return Err(Error::new(
            StatusCode::FORBIDDEN,
            "this grant permits observation only",
        ));
    }
    if matches!(cmd, Action::Eval { .. }) && !p.allow_eval {
        return Err(Error::new(
            StatusCode::FORBIDDEN,
            "this grant does not permit JavaScript evaluation",
        ));
    }
    s.last_used = Instant::now();
    s.invalidate_thumb();
    let selector = s.profile.ready_selector.clone();
    let origin = s.profile.origin();
    if matches!(cmd, Action::Challenge) {
        s.record.challenge();
        s.record.checked(now());
        s.record.last_check_result = Some("needs_sign_in".into());
        s.stop_watchers(true).await;
        s.lease = None;
        st.save(&s).await?;
        return Ok(Json(json!({"status":"needs_sign_in"})));
    }
    if !human {
        if let Some(lease) = &mut s.lease {
            lease.renew();
        }
        let b = s.browser.as_ref().ok_or_else(fail)?;
        let page = b.page(&selector).await?;
        if matches!(cmd, Action::Navigate { .. }) {
            ensure_reachable(&page)?;
        } else {
            ensure_page(&s, &page)?;
        }
    }
    let b = s.browser.as_ref().ok_or_else(fail)?;
    let mut reply = json!({"ok": true});
    match cmd {
        Action::Read => {
            let (page, ready) = b.read(&origin, &selector).await?;
            if ready {
                event.detail("Read page with signed-in element");
                s.record.checked(now());
                s.record.last_synced = s.record.last_checked;
                s.record.last_check_result = Some(
                    if s.record.check_verified {
                        "verified"
                    } else {
                        "unverified_selector"
                    }
                    .into(),
                );
                s.record.error = false;
                st.save(&s).await?;
            }
            return Ok(Json(page));
        }
        Action::CheckCandidates if !human => {
            return Ok(Json(b.check_candidates(&origin).await?));
        }
        Action::Navigate {
            url,
            wait_selector,
            wait_text,
            timeout_ms,
        } => {
            let target = website(&url).map_err(bad)?;
            if target.origin().ascii_serialization() != origin {
                return Err(bad("navigation must stay on the profile's origin"));
            }
            let wait_ms = if wait_selector.is_some() || wait_text.is_some() {
                Some(bounded_ms(
                    timeout_ms,
                    DEFAULT_WAIT_MS,
                    MAX_WAIT_MS,
                    "wait timeout must be between 1 and 30000 ms",
                )?)
            } else {
                None
            };
            b.navigate(target.as_str()).await?;
            if let Some(ms) = wait_ms {
                reply = b
                    .wait_until(
                        &origin,
                        wait_selector.as_deref(),
                        wait_text.as_deref(),
                        Duration::from_millis(ms),
                    )
                    .await?
                    .map_err(element_error)?;
            }
            Ok(())
        }
        Action::Wait {
            selector,
            text,
            timeout_ms,
        } => {
            let default = if selector.is_some() || text.is_some() {
                DEFAULT_WAIT_MS
            } else {
                1_000
            };
            let ms = bounded_ms(
                timeout_ms,
                default,
                MAX_WAIT_MS,
                "wait timeout must be between 1 and 30000 ms",
            )?;
            reply = b
                .wait_until(
                    &origin,
                    selector.as_deref(),
                    text.as_deref(),
                    Duration::from_millis(ms),
                )
                .await?
                .map_err(element_error)?;
            Ok(())
        }
        Action::Click {
            selector,
            timeout_ms,
        } => {
            let ms = bounded_ms(
                timeout_ms,
                DEFAULT_ACTION_WAIT_MS,
                MAX_ACTION_WAIT_MS,
                "element wait timeout must be between 1 and 15000 ms",
            )?;
            if let Err(err) = b
                .click(&selector, &origin, Duration::from_millis(ms))
                .await?
            {
                return Err(element_error(err));
            }
            Ok(())
        }
        Action::Fill {
            selector,
            text,
            timeout_ms,
        } => {
            let ms = bounded_ms(
                timeout_ms,
                DEFAULT_ACTION_WAIT_MS,
                MAX_ACTION_WAIT_MS,
                "element wait timeout must be between 1 and 15000 ms",
            )?;
            if let Err(err) = b
                .fill(&selector, &text, &origin, Duration::from_millis(ms))
                .await?
            {
                return Err(element_error(err));
            }
            Ok(())
        }
        Action::Eval { script, timeout_ms } => {
            if script.trim().is_empty() || script.len() > 65_536 {
                return Err(bad("script must be between 1 and 65536 bytes"));
            }
            let ms = bounded_ms(
                timeout_ms,
                DEFAULT_EVAL_TIMEOUT_MS,
                MAX_EVAL_TIMEOUT_MS,
                "evaluation timeout must be between 1 and 30000 ms",
            )?;
            let value = b.eval(&script, &origin, ms).await?.map_err(eval_error)?;
            reply = json!({"value": value});
            Ok(())
        }
        Action::Scroll { x, y, selector } => {
            if let Err(err) = b.scroll(x, y, selector.as_deref(), &origin).await? {
                return Err(element_error(err));
            }
            Ok(())
        }
        Action::Pointer { x, y } if human => b.pointer(x, y).await,
        Action::Text { text } if human => b.text(&text).await,
        Action::Key { key } if human => b.key(&key).await,
        _ => return Err(bad("operator takeover required for interactive input")),
    }?;
    if !human {
        let page = b.page(&selector).await?;
        ensure_page(&s, &page)?;
    }
    Ok(Json(reply))
}
pub async fn visual_action(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Extension(event): Extension<EventContext>,
    Json(action): Json<crate::visual::VisualAction>,
) -> Result<Json<Value>> {
    use crate::visual::VisualAction;
    event.detail(match &action {
        VisualAction::Screenshot => "Capture screenshot",
        VisualAction::Click { .. } => "Click coordinates",
        VisualAction::Scroll { .. } => "Scroll desktop",
        VisualAction::Key { .. } => "Press key",
        VisualAction::Type { .. } => "Type text",
    });
    use base64::{Engine, engine::general_purpose::STANDARD};

    let principal = st.access.auth(&h)?;
    let mut session = st.get(&h, &id).await?;
    let lease_id = lease_header(&h)?;
    if session.lease(&principal.name, lease_id)?.human {
        return Err(private());
    }
    if action.sends_input() && !principal.allow_visual_input {
        return Err(Error::new(
            StatusCode::FORBIDDEN,
            "this grant permits visual observation only",
        ));
    }
    if !action.validate() {
        return Err(bad(
            "visual input is outside the screen or contains unsupported text",
        ));
    }
    if let Some(lease) = &mut session.lease {
        lease.renew();
    }
    let selector = session.profile.ready_selector.clone();
    let browser = session.browser.as_ref().ok_or_else(fail)?;
    browser.ensure_desktop_viewport().await;
    if !browser.single_tab().await? {
        return Err(bad("visual control requires a single browser tab"));
    }
    let page = browser.page(&selector).await?;
    ensure_page(&session, &page)?;
    let remaining = session.lease(&principal.name, lease_id)?.remaining();
    session.last_used = Instant::now();
    let browser = session.browser.as_ref().ok_or_else(fail)?;
    let screenshot = tokio::time::timeout(remaining, browser.visual(action))
        .await
        .map_err(|_| crate::access::stale())??;
    if !browser.single_tab().await? {
        return Err(bad("visual control requires a single browser tab"));
    }
    let page = browser.page(&selector).await?;
    ensure_page(&session, &page)?;
    session.lease(&principal.name, lease_id)?;
    session.invalidate_thumb();
    Ok(Json(json!({"png": STANDARD.encode(screenshot)})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgrammaticSetting {
    enabled: bool,
}

pub async fn set_programmatic(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Extension(event): Extension<EventContext>,
    Json(setting): Json<ProgrammaticSetting>,
) -> Result<Json<View>> {
    st.access.auth(&h)?.require_operator()?;
    let mut session = st.get(&h, &id).await?;
    session.expire();
    if session.lease.is_some() {
        return Err(busy());
    }
    let previous = session.profile.programmatic;
    event.detail(match (previous, setting.enabled) {
        (false, true) => "Enabled programmatic access",
        (true, false) => "Disabled programmatic access",
        _ => "Setting already matched",
    });
    if previous != setting.enabled {
        session.profile.programmatic = setting.enabled;
        if let Err(error) = st.save(&session).await {
            session.profile.programmatic = previous;
            return Err(error);
        }
        close_browser(
            &st,
            &mut session,
            "Browser closed after programmatic access changed",
        )
        .await;
    }
    Ok(Json(session.view()))
}

pub async fn programmatic_action(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Extension(event): Extension<EventContext>,
    Json(action): Json<crate::programmatic::Action>,
) -> Result<Json<Value>> {
    use crate::programmatic::Action;
    event.detail(match &action {
        Action::Snapshot { .. } => "Inspect page elements",
        Action::Click { .. } => "Click element",
        Action::Fill { .. } => "Fill field",
        Action::Hover { .. } => "Hover over element",
        Action::ScrollIntoView { .. } => "Scroll element into view",
        Action::Scroll { .. } => "Scroll page",
        Action::Press { .. } => "Press key",
    });
    let principal = st.access.auth(&h)?;
    let mut session = st.get(&h, &id).await?;
    let lease_id = lease_header(&h)?;
    if session.lease(&principal.name, lease_id)?.human {
        return Err(private());
    }
    if !session.profile.programmatic {
        return Err(bad("programmatic tools are disabled for this profile"));
    }
    if action.sends_input() && !principal.allow_input {
        return Err(Error::new(
            StatusCode::FORBIDDEN,
            "this grant permits observation only",
        ));
    }
    if !action.validate() {
        return Err(bad("invalid programmatic browser action parameters"));
    }
    if let Some(lease) = &mut session.lease {
        lease.renew();
    }
    let selector = session.profile.ready_selector.clone();
    let page = session
        .browser
        .as_ref()
        .ok_or_else(fail)?
        .page(&selector)
        .await?;
    ensure_page(&session, &page)?;
    let remaining = session.lease(&principal.name, lease_id)?.remaining();
    if remaining < crate::programmatic::DEADLINE {
        return Err(bad("renew the lease before using programmatic tools"));
    }
    session.last_used = Instant::now();
    session.invalidate_thumb();
    let browser = session.browser.as_ref().ok_or_else(fail)?;
    let result = tokio::time::timeout(remaining, browser.agent_browser(lease_id, action))
        .await
        .map_err(|_| crate::access::stale())?;
    let page = browser.page(&selector).await?;
    ensure_page(&session, &page)?;
    session.lease(&principal.name, lease_id)?;
    Ok(Json(result?))
}

pub async fn thumbnail(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    frame(&st, &h, &id, true).await
}
pub async fn watch(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    frame(&st, &h, &id, false).await
}
pub async fn frame_view(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Extension(event): Extension<EventContext>,
) -> Result<Response> {
    let denied = || Error::new(StatusCode::UNAUTHORIZED, "valid lease view token required");
    let token = h
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(denied)?;
    let handle = st
        .sessions
        .read()
        .await
        .get(&id)
        .map(|entry| entry.session.clone())
        .ok_or_else(denied)?;
    let mut s = handle.lock_owned().await;
    s.expire();
    let lease = s
        .lease
        .as_ref()
        .filter(|lease| lease.matches_view_token(token))
        .ok_or_else(denied)?;
    event.actor(&lease.user, lease.user == OPERATOR);
    let b = s.browser.as_ref().ok_or_else(fail)?;
    let page = b.page(&s.profile.ready_selector).await?;
    ensure_page(&s, &page)?;
    let b = s.browser.as_ref().ok_or_else(fail)?;
    let bytes = Bytes::from(b.screenshot(false).await?);
    let page = b.page(&s.profile.ready_selector).await?;
    ensure_page(&s, &page)?;
    Ok(image(bytes, now()))
}
pub async fn watch_desktop(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    let p = st.access.auth(&h)?;
    let mut s = st.get(&h, &id).await?;
    s.expire();
    let human = s.lease.as_ref().is_some_and(|l| l.human);
    let sign_in_preview = s.record.needs_sign_in && !human;
    if human || (sign_in_preview && !p.operator) {
        return Err(private());
    }
    if sign_in_preview {
        s.open(&st).await?;
    }
    let Some(b) = s.browser.as_ref() else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    if !sign_in_preview {
        let page = b.page(&s.profile.ready_selector).await?;
        ensure_page(&s, &page)?;
    }
    let ticket = s.issue_watch_ticket(&p.name, p.operator, desktop::watch_credential(&h));
    Ok((
        [(header::SET_COOKIE, desktop::watch_cookie(&id, &ticket)?)],
        Json(json!({"url": format!("/watch/{id}/"), "expires_at": now() + WATCH_TTL.as_secs()})),
    )
        .into_response())
}
async fn frame(st: &Shared, h: &HeaderMap, id: &str, small: bool) -> Result<Response> {
    let p = st.access.auth(h)?;
    let mut s = st.get(h, id).await?;
    s.expire();
    let human = s.lease.as_ref().is_some_and(|l| l.human);
    let controller =
        human && !small && p.operator && s.lease(&p.name, lease_header(h).unwrap_or("")).is_ok();
    let sign_in_preview = s.record.needs_sign_in && !human;
    if (human && !controller) || (sign_in_preview && !p.operator) {
        return Err(private());
    }
    if small
        && let Some(thumb) = &s.thumb
        && (s.browser.is_none()
            || thumb
                .cached_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(1)))
    {
        return Ok(image(thumb.bytes.clone(), thumb.captured));
    }
    if sign_in_preview {
        s.open(st).await?;
    }
    let Some(b) = s.browser.as_ref() else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    if !controller && !sign_in_preview {
        let page = b.page(&s.profile.ready_selector).await?;
        ensure_page(&s, &page)?;
    }
    let b = s.browser.as_ref().ok_or_else(fail)?;
    let bytes = Bytes::from(b.screenshot(small).await?);
    if !controller && !sign_in_preview {
        let page = b.page(&s.profile.ready_selector).await?;
        ensure_page(&s, &page)?;
    }
    if small {
        let captured = st.save_thumbnail(&s.profile.id, &bytes).await;
        s.set_thumb(captured, bytes.clone());
        return Ok(image(bytes, captured));
    }
    Ok(image(bytes, now()))
}

fn image(bytes: Bytes, captured: u64) -> Response {
    let mut response = ([(header::CONTENT_TYPE, "image/png")], bytes).into_response();
    response
        .headers_mut()
        .insert("x-frame-captured-at", captured.into());
    response
}
