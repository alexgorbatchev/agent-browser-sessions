mod access;
mod audit;
mod browser;
mod desktop;
mod devtools;
mod egress;
mod gateway;
mod handlers;
mod mobile;
mod programmatic;
mod scheduler;
mod session;
mod store;
mod visual;

use access::{Access, Grant};
use anyhow::{Context, Result};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, header},
    middleware,
    routing::{get, get_service, post},
};
use std::{env, path::PathBuf, time::Duration};
use store::{Shared, Store};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

fn routes(st: Shared, web: PathBuf, gateway: Option<gateway::Gateway>) -> Router {
    use handlers::*;
    let mut router = Router::new()
        .route("/health", get(|| async { "OK" }))
        .route("/api/whoami", get(who))
        .route("/api/audit", get(audit::list))
        .route("/api/sessions", get(list).post(create))
        .route("/api/provision", post(provision))
        .route(
            "/api/sessions/{id}",
            get(get_profile).put(edit_session).patch(edit_session),
        )
        .route("/api/sessions/{id}/lifecycle", post(lifecycle))
        .route("/api/sessions/{id}/schedule", post(setup_check))
        .route("/api/sessions/{id}/schedule/disable", post(disable_check))
        .route("/api/sessions/{id}/acquire", post(acquire))
        .route("/api/sessions/{id}/takeover", post(takeover))
        .route("/api/sessions/{id}/renew", post(renew))
        .route("/api/sessions/{id}/abandon", post(abandon))
        .route("/api/sessions/{id}/release", post(release))
        .route("/api/sessions/{id}/action", post(action))
        .route("/api/sessions/{id}/visual", post(visual_action))
        .route(
            "/api/sessions/{id}/programmatic",
            post(programmatic_action).put(set_programmatic),
        )
        .route("/api/sessions/{id}/thumbnail", get(thumbnail))
        .route("/api/sessions/{id}/watch", get(watch))
        .route("/api/sessions/{id}/frame", get(frame_view))
        .route("/watch/{id}/ticket", post(watch_desktop));
    if let Some(gateway) = gateway {
        let index = || get_service(ServeFile::new(web.join("index.html")));
        router = router.merge(
            Router::new()
                .route("/", index())
                .route("/index.html", index())
                .route("/sign-in/{id}", index())
                .route("/sign-in/api/whoami", get(who))
                .route("/sign-in/api/audit", get(audit::list))
                .route("/sign-in/api/sessions", get(list).post(create))
                .route(
                    "/sign-in/api/sessions/{id}",
                    get(get_profile).put(edit_session).patch(edit_session),
                )
                .route("/sign-in/api/sessions/{id}/lifecycle", post(lifecycle))
                .route("/sign-in/api/sessions/{id}/thumbnail", get(thumbnail))
                .route("/sign-in/api/sessions/{id}/takeover", post(takeover))
                .route("/sign-in/api/sessions/{id}/renew", post(renew))
                .route("/sign-in/api/sessions/{id}/release", post(release))
                .route("/sign-in/api/sessions/{id}/abandon", post(abandon))
                .route("/sign-in/watch/{id}/ticket", post(watch_desktop))
                .layer(middleware::from_fn_with_state(
                    gateway,
                    gateway::authenticate,
                )),
        );
    }
    router
        .fallback_service(ServeDir::new(web))
        .layer(DefaultBodyLimit::max(96 * 1024))
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'"),
        ))
        .route("/desktop/{id}/", get(desktop::viewer))
        .route("/desktop/{id}/mobile", get(mobile::viewer))
        .route("/desktop/{id}/{*asset}", get(desktop::viewer))
        .route("/watch/{id}/", get(desktop::watch_viewer))
        .route("/watch/{id}/{*asset}", get(desktop::watch_viewer))
        .route_layer(middleware::from_fn_with_state(st.clone(), audit::record))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::HeaderName::from_static("referrer-policy"),
            HeaderValue::from_static("no-referrer"),
        ))
        .with_state(st)
}
async fn shutdown() {
    #[cfg(unix)]
    {
        if let Ok(mut term) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! {_=term.recv()=>(),_=tokio::signal::ctrl_c()=>()};
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
#[tokio::main]
async fn main() -> Result<()> {
    let token = env::var("SESSIONS_ADMIN_TOKEN").context("SESSIONS_ADMIN_TOKEN is required")?;
    let gateway = gateway::Gateway::load(&token)?;
    let mut grants: Vec<Grant> = match env::var_os("SESSIONS_AGENTS_FILE") {
        Some(path) => serde_json::from_slice(
            &tokio::fs::read(path)
                .await
                .context("could not read agent grants")?,
        )?,
        None => vec![],
    };
    match env::var("SESSIONS_AGENTS_JSON") {
        Ok(json) => grants.extend(serde_json::from_str::<Vec<Grant>>(&json).map_err(|_| {
            anyhow::anyhow!("SESSIONS_AGENTS_JSON must contain a JSON array of grants")
        })?),
        Err(env::VarError::NotPresent) => {}
        Err(err) => return Err(err).context("could not read SESSIONS_AGENTS_JSON"),
    }
    let access = Access::new(token, grants)?;
    let proxy = egress::start().await?;
    let st = Store::load(
        access,
        env::var_os("SESSIONS_DATA_DIR")
            .unwrap_or_else(|| "data".into())
            .into(),
        proxy,
        gateway.as_ref().map(|auth| auth.base.clone()),
    )
    .await?;
    let web = env::var_os("SESSIONS_WEB_DIR")
        .unwrap_or_else(|| "web".into())
        .into();
    let listener = tokio::net::TcpListener::bind(
        env::var("SESSIONS_BIND").unwrap_or_else(|_| "127.0.0.1:8080".into()),
    )
    .await?;
    let task = tokio::spawn(scheduler::run(st.clone()));
    axum::serve(listener, routes(st.clone(), web, gateway))
        .with_graceful_shutdown(shutdown())
        .await?;
    task.abort();
    let handles: Vec<_> = st
        .sessions
        .read()
        .await
        .values()
        .map(|entry| entry.session.clone())
        .collect();
    for handle in handles {
        let mut session = handle.lock().await;
        session.stop_watchers(false).await;
        session.lease = None;
        if let Some(b) = session.browser.take() {
            if let Ok(Ok(bytes)) =
                tokio::time::timeout(Duration::from_secs(2), b.screenshot(true)).await
            {
                let _ = st.save_thumbnail(&session.profile.id, &bytes).await;
            }
            b.close().await;
        }
    }
    Ok(())
}
