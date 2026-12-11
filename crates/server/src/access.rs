use axum::{
    Json,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{borrow::Cow, collections::HashSet};
use subtle::ConstantTimeEq;

pub const OPERATOR: &str = "operator";

#[derive(Debug)]
pub struct Error(pub StatusCode, pub Cow<'static, str>);
impl Error {
    pub fn new(status: StatusCode, message: impl Into<Cow<'static, str>>) -> Self {
        Self(status, message.into())
    }
}
impl From<anyhow::Error> for Error {
    fn from(_: anyhow::Error) -> Self {
        fail()
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let reason = match &self.1 {
            Cow::Borrowed(reason) => Some(crate::audit::FailureReason(reason)),
            Cow::Owned(_) => None,
        };
        let mut response = (self.0, Json(json!({"error":self.1}))).into_response();
        if let Some(reason) = reason {
            response.extensions_mut().insert(reason);
        }
        response
    }
}
pub type Result<T> = std::result::Result<T, Error>;
pub fn bad(message: &'static str) -> Error {
    Error::new(StatusCode::BAD_REQUEST, message)
}
pub fn bad_detail(message: String) -> Error {
    Error::new(StatusCode::BAD_REQUEST, message)
}
pub fn fail() -> Error {
    Error::new(
        StatusCode::BAD_GATEWAY,
        "browser operation failed; check the site and browser runtime",
    )
}
pub fn busy() -> Error {
    Error::new(
        StatusCode::CONFLICT,
        "session is controlled by another lease",
    )
}
pub fn private() -> Error {
    Error::new(
        StatusCode::LOCKED,
        "session requires private operator control",
    )
}
pub fn stale() -> Error {
    Error::new(StatusCode::CONFLICT, "invalid, expired or superseded lease")
}
#[derive(Clone, Debug)]
pub struct Principal {
    pub name: String,
    pub operator: bool,
    pub allow_input: bool,
    pub allow_visual_input: bool,
    pub allow_eval: bool,
    pub allow_provision: bool,
    manage_existing: bool,
    sessions: HashSet<String>,
    hash: [u8; 32],
}
#[derive(Deserialize)]
pub struct Grant {
    pub name: String,
    pub token: String,
    #[serde(default)]
    pub allow_input: bool,
    #[serde(default)]
    pub allow_visual_input: bool,
    #[serde(default)]
    pub allow_eval: bool,
    #[serde(default)]
    pub allow_provision: bool,
    #[serde(default)]
    pub manage_existing: bool,
    pub sessions: HashSet<String>,
}
pub struct Access(Vec<Principal>);
impl Access {
    pub fn new(token: String, grants: Vec<Grant>) -> anyhow::Result<Self> {
        let mut users = vec![];
        let mut hashes = HashSet::new();
        let mut names = HashSet::new();
        for (g, operator) in std::iter::once((
            Grant {
                name: OPERATOR.into(),
                token,
                allow_input: true,
                allow_visual_input: true,
                allow_eval: true,
                allow_provision: true,
                manage_existing: true,
                sessions: HashSet::new(),
            },
            true,
        ))
        .chain(grants.into_iter().map(|g| (g, false)))
        {
            let hash: [u8; 32] = Sha256::digest(g.token.as_bytes()).into();
            anyhow::ensure!(
                g.token.len() >= 32
                    && !g.name.trim().is_empty()
                    && names.insert(g.name.clone())
                    && hashes.insert(hash),
                "configure distinct tokens of at least 32 bytes and unique principal names"
            );
            users.push(Principal {
                name: g.name,
                operator,
                allow_input: g.allow_input,
                allow_visual_input: g.allow_input && g.allow_visual_input,
                allow_eval: g.allow_eval,
                allow_provision: g.allow_provision,
                manage_existing: g.manage_existing,
                sessions: g.sessions,
                hash,
            });
        }
        Ok(Self(users))
    }
    pub fn auth(&self, h: &HeaderMap) -> Result<&Principal> {
        let denied = || Error::new(StatusCode::UNAUTHORIZED, "bearer authentication required");
        let token = h
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(denied)?;
        let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        self.0
            .iter()
            .find(|p| p.hash.ct_eq(&hash).into())
            .ok_or_else(denied)
    }
}
impl Principal {
    pub fn require_management(&self, provisioned_by: Option<&str>) -> Result<()> {
        self.require_provision()?;
        if self.operator || self.manage_existing || provisioned_by == Some(self.name.as_str()) {
            return Ok(());
        }
        Err(Error::new(
            StatusCode::FORBIDDEN,
            "profile management permission required",
        ))
    }

    pub fn allowed(&self, id: &str, provisioned_by: Option<&str>) -> bool {
        self.operator
            || self.sessions.contains(id)
            || (self.allow_provision && provisioned_by == Some(self.name.as_str()))
    }
    pub fn require_provision(&self) -> Result<()> {
        if self.allow_provision {
            Ok(())
        } else {
            Err(Error::new(
                StatusCode::FORBIDDEN,
                "profile provisioning permission required",
            ))
        }
    }
    pub fn require_operator(&self) -> Result<()> {
        if self.operator {
            Ok(())
        } else {
            Err(Error::new(
                StatusCode::FORBIDDEN,
                "operator permission required",
            ))
        }
    }
}
