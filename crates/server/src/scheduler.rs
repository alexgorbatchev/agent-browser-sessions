use crate::{
    browser::CHECK_READY_WAIT,
    session::{Session, now},
    store::Shared,
};
use axum::body::Bytes;
use std::time::Duration;

const WAKE_CAPTURE_DELAY: Duration = Duration::from_secs(30);
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(3);

pub async fn run(st: Shared) {
    let hook = std::env::var("SESSIONS_NOTIFICATION_WEBHOOK")
        .ok()
        .filter(|v| !v.is_empty());
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let handles: Vec<_> = st
            .sessions
            .read()
            .await
            .values()
            .map(|entry| entry.session.clone())
            .collect();
        for handle in handles {
            let Ok(mut s) = handle.try_lock_owned() else {
                continue;
            };
            if s.record.stopped() {
                continue;
            }
            s.expire();
            s.prune_watch_tickets();
            if let (Some(endpoint), Some(event)) = (&hook, s.record.notification.clone())
                && s.record.notify_after <= now()
                && s.lease.is_none()
                && !(s.record.check_after_resume && s.profile.refresh_seconds > 0)
            {
                let endpoint = endpoint.clone();
                let st = st.clone();
                tokio::spawn(async move {
                    let profile = s.profile.id.clone();
                    let delivered=tokio::task::spawn_blocking(move || {
                        let agent:ureq::Agent=ureq::Agent::config_builder().max_redirects(0)
                            .timeout_global(Some(Duration::from_secs(5))).build().into();
                        agent.post(endpoint).header("Idempotency-Key",&event)
                            .send_json(serde_json::json!({"event":"needs_sign_in","event_id":event,"session_id":profile}))
                            .is_ok_and(|r|r.status().is_success())
                    }).await.unwrap_or(false);
                    if delivered {
                        s.record.notification = None;
                    } else {
                        s.record.notify_after = now() + 300;
                    }
                    if st.save(&s).await.is_err() {
                        eprintln!("could not persist notification state");
                    }
                });
            } else if s.due(now()) || s.needs_recovery_check() {
                let recovery = s.needs_recovery_check();
                s.record.recheck_after_control = false;
                let st = st.clone();
                tokio::spawn(async move {
                    let started = std::time::Instant::now();
                    let result = check(&st, &mut s).await;
                    let observed = now();
                    s.record.checked(observed);
                    s.record.error = matches!(result, Check::Unavailable);
                    let (outcome, detail) = match result {
                        Check::Matched => {
                            s.record.needs_sign_in = false;
                            s.record.notification = None;
                            s.record.last_synced = Some(observed);
                            s.record.last_refreshed = Some(observed);
                            if s.record.check_verified {
                                ("verified", "Verified sign-in element found")
                            } else {
                                ("unverified_selector", "Unverified selector matched")
                            }
                        }
                        Check::Missing | Check::OffSite => {
                            s.record.challenge();
                            s.stop_watchers(true).await;
                            let detail = if matches!(result, Check::OffSite) {
                                "Check page ended on a different origin"
                            } else {
                                "Signed-in element was missing"
                            };
                            ("needs_sign_in", detail)
                        }
                        Check::Unavailable => {
                            ("failed", "Could not check the page. Sign-in state unknown")
                        }
                    };
                    s.record.last_check_result = Some(outcome.into());
                    st.audit
                        .sign_in_check(
                            &s.profile.id,
                            observed,
                            recovery,
                            outcome,
                            detail,
                            started.elapsed(),
                        )
                        .await;
                    if let Some(b) = s.browser.as_ref()
                        && let Ok(Ok(bytes)) =
                            tokio::time::timeout(CAPTURE_TIMEOUT, b.screenshot(true)).await
                    {
                        let bytes = Bytes::from(bytes);
                        let captured = st.save_thumbnail(&s.profile.id, &bytes).await;
                        s.set_thumb(captured, bytes);
                    } else {
                        s.invalidate_thumb();
                    }
                    if st.save(&s).await.is_err() {
                        eprintln!("could not persist scheduled check");
                    }
                });
            } else if s.lease.is_none()
                && !s.wake_captured
                && s.browser.is_some()
                && s.opened_at
                    .is_some_and(|at| at.elapsed() >= WAKE_CAPTURE_DELAY)
            {
                s.wake_captured = true;
                let st = st.clone();
                tokio::spawn(async move {
                    if let Some(b) = s.browser.as_ref()
                        && let Ok(Ok(bytes)) =
                            tokio::time::timeout(CAPTURE_TIMEOUT, b.screenshot(true)).await
                    {
                        let bytes = Bytes::from(bytes);
                        let captured = st.save_thumbnail(&s.profile.id, &bytes).await;
                        s.set_thumb(captured, bytes);
                    }
                });
            } else if s.lease.is_none()
                && !s.has_watchers()
                && s.last_used.elapsed() > Duration::from_secs(600)
                && let Some(b) = s.browser.take()
            {
                s.opened_at = None;
                let st = st.clone();
                tokio::spawn(async move {
                    s.stop_watchers(false).await;
                    if let Ok(Ok(bytes)) =
                        tokio::time::timeout(CAPTURE_TIMEOUT, b.screenshot(true)).await
                    {
                        let bytes = Bytes::from(bytes);
                        let captured = st.save_thumbnail(&s.profile.id, &bytes).await;
                        s.set_thumb(captured, bytes);
                    }
                    b.close().await;
                    st.audit
                        .browser_event(
                            &s.profile.id,
                            "Browser closed after 10 minutes of inactivity",
                        )
                        .await;
                });
            }
        }
    }
}
enum Check {
    Matched,
    Missing,
    OffSite,
    Unavailable,
}

async fn check(st: &Shared, s: &mut Session) -> Check {
    inspect_page(st, s).await.unwrap_or(Check::Unavailable)
}

async fn inspect_page(st: &Shared, s: &mut Session) -> anyhow::Result<Check> {
    let url = s.profile.check_url().to_owned();
    let selector = s.profile.ready_selector.clone();
    let navigate = s.browser.is_some() || url != s.profile.url;
    let b = s.open(st).await?;
    if navigate {
        b.navigate(&url).await?;
    }
    let p = b.wait_for_page(&selector, CHECK_READY_WAIT).await?;
    anyhow::ensure!(
        !p.url.starts_with("chrome-error:") && p.url != "about:blank",
        "unreachable site"
    );
    // The configured selector is the only sign-in signal: the session is signed
    // in exactly when the check page stays on the profile's origin and shows it.
    Ok(if !s.on_site(&p) {
        Check::OffSite
    } else if p.ready {
        Check::Matched
    } else {
        Check::Missing
    })
}
