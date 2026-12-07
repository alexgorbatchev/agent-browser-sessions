mod access;
mod browser;
mod desktop;
mod egress;
mod handlers;
mod scheduler;
mod session;
mod store;

use access::{Access, Grant};
use anyhow::{Context, Result};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, header},
    routing::{get, post},
};
use std::{env, path::PathBuf};
use store::{Shared, Store};
use tower_http::{services::ServeDir, set_header::SetResponseHeaderLayer};

fn routes(st: Shared, web: PathBuf) -> Router {
    use handlers::*;
    Router::new()
        .route("/health", get(|| async { "OK" }))
        .route("/api/whoami", get(who))
        .route("/api/sessions", get(list).post(create))
        .route("/api/sessions/{id}", get(get_profile))
        .route("/api/sessions/{id}/acquire", post(acquire))
        .route("/api/sessions/{id}/takeover", post(takeover))
        .route("/api/sessions/{id}/renew", post(renew))
        .route("/api/sessions/{id}/abandon", post(abandon))
        .route("/api/sessions/{id}/release", post(release))
        .route("/api/sessions/{id}/action", post(action))
        .route("/api/sessions/{id}/thumbnail", get(thumbnail))
        .route("/api/sessions/{id}/watch", get(watch))
        .fallback_service(ServeDir::new(web))
        .layer(DefaultBodyLimit::max(96 * 1024))
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'"),
        ))
        .route("/desktop/{id}/", get(desktop::viewer))
        .route("/desktop/{id}/{*asset}", get(desktop::viewer))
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
    let grants: Vec<Grant> = match env::var_os("SESSIONS_AGENTS_FILE") {
        Some(path) => serde_json::from_slice(
            &tokio::fs::read(path)
                .await
                .context("could not read agent grants")?,
        )?,
        None => vec![],
    };
    let access = Access::new(token, grants)?;
    let proxy = egress::start().await?;
    let st = Store::load(
        access,
        env::var_os("SESSIONS_DATA_DIR")
            .unwrap_or_else(|| "data".into())
            .into(),
        proxy,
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
    axum::serve(listener, routes(st.clone(), web))
        .with_graceful_shutdown(shutdown())
        .await?;
    task.abort();
    let handles: Vec<_> = st.sessions.read().await.values().cloned().collect();
    for handle in handles {
        let mut session = handle.lock().await;
        session.lease = None;
        if let Some(b) = session.browser.take() {
            b.close().await;
        }
    }
    Ok(())
}
