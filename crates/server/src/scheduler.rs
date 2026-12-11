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
            s.expire();
            s.prune_watch_tickets();
            if let (Some(endpoint), Some(event)) = (&hook, s.record.notification.clone())
                && s.record.notify_after <= now()
                && s.lease.is_none()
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
                let recovery = s.record.recheck_after_control;
                s.record.recheck_after_control = false;
                let st = st.clone();
                tokio::spawn(async move {
                    s.record.last_checked = Some(now());
                    match check(&st, &mut s).await {
                        Ok(ready) => {
                            s.record.error = false;
                            if !ready {
                                s.record.challenge();
                                s.record.last_check_result = Some("needs_sign_in".into());
                                s.stop_watchers(true).await;
                            }
                            if ready {
                                if recovery {
                                    s.record.needs_sign_in = false;
                                    s.record.notification = None;
                                }
                                s.record.last_synced = s.record.last_checked;
                                s.record.last_refreshed = Some(now());
                                s.record.last_check_result = Some(
                                    if s.record.check_verified {
                                        "verified"
                                    } else {
                                        "unverified_selector"
                                    }
                                    .into(),
                                );
                            }
                        }
                        Err(_) => {
                            s.record.error = true;
                            s.record.last_check_result = Some("failed".into());
                        }
                    }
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
                    drop(s)
                });
            }
        }
    }
}
async fn check(st: &Shared, s: &mut Session) -> anyhow::Result<bool> {
    let url = s.profile.check_url().to_owned();
    let selector = s.profile.ready_selector.clone();
    let navigate = s.browser.is_some() || url != s.profile.url;
    let b = s.open(&st.dir, st.proxy).await?;
    if navigate {
        b.navigate(&url).await?;
    }
    let p = b.wait_for_page(&selector, CHECK_READY_WAIT).await?;
    anyhow::ensure!(
        !p.url.starts_with("chrome-error:") && p.url != "about:blank",
        "unreachable site"
    );
    if !s.protected_page(&p) {
        return Ok(false);
    }
    // A changed selector or a slowly rendered page alone does not establish
    // logout. Keep the failure retryable until the browser sees a challenge.
    anyhow::ensure!(p.ready, "expected authenticated content is missing");
    Ok(true)
}
