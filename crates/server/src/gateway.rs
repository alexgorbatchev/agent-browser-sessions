use crate::access::{Error, OPERATOR};
use anyhow::{Context, Result, ensure};
use axum::{
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::Response,
};
use sha2::{Digest, Sha256};
use std::env;
use subtle::ConstantTimeEq;
use url::Url;

#[derive(Clone)]
pub struct Gateway {
    pub base: Url,
    key_hash: [u8; 32],
    user: HeaderValue,
    bearer: HeaderValue,
}

impl Gateway {
    pub fn load(admin: &str) -> Result<Option<Self>> {
        let Ok(base) = env::var("SESSIONS_SIGN_IN_BASE") else {
            return Ok(None);
        };
        let base = Url::parse(&base).context("invalid SESSIONS_SIGN_IN_BASE")?;
        ensure!(
            base.scheme() == "https"
                && base.host().is_some()
                && base.username().is_empty()
                && base.password().is_none()
                && base.path() == "/"
                && base.query().is_none()
                && base.fragment().is_none(),
            "SESSIONS_SIGN_IN_BASE must be an HTTPS origin"
        );
        let key = env::var("SESSIONS_GATEWAY_KEY").context("SESSIONS_GATEWAY_KEY is required")?;
        ensure!(
            key.len() >= 32 && key != admin,
            "configure a distinct gateway key of at least 32 bytes"
        );
        let user =
            env::var("SESSIONS_GATEWAY_USER").context("SESSIONS_GATEWAY_USER is required")?;
        ensure!(
            !user.trim().is_empty(),
            "configure the expected gateway user"
        );
        let mut bearer = HeaderValue::from_str(&format!("Bearer {admin}"))?;
        bearer.set_sensitive(true);
        Ok(Some(Self {
            base,
            key_hash: Sha256::digest(key.as_bytes()).into(),
            user: HeaderValue::from_str(&user)?,
            bearer,
        }))
    }
}

pub async fn authenticate(
    State(gateway): State<Gateway>,
    mut request: Request,
    next: Next,
) -> Result<Response, Error> {
    let headers = request.headers();
    let trusted = headers.get("x-sessions-gateway").is_some_and(|key| {
        let hash: [u8; 32] = Sha256::digest(key.as_bytes()).into();
        bool::from(gateway.key_hash.ct_eq(&hash))
    }) && headers.get("x-forwarded-user") == Some(&gateway.user);
    if !trusted {
        return Err(Error::new(
            StatusCode::UNAUTHORIZED,
            "operator sign-in required",
        ));
    }
    if let Some(event) = request.extensions().get::<crate::audit::EventContext>() {
        event.actor(OPERATOR, true);
    }
    if !request.method().is_safe()
        && !headers.get(header::ORIGIN).is_some_and(|origin| {
            origin.as_bytes() == gateway.base.origin().ascii_serialization().as_bytes()
        })
    {
        return Err(Error::new(
            StatusCode::FORBIDDEN,
            "same-origin sign-in required",
        ));
    }
    request
        .headers_mut()
        .insert(header::AUTHORIZATION, gateway.bearer);
    Ok(next.run(request).await)
}
