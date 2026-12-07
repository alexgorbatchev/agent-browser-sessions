use crate::{
    access::{Access, Error, Result, bad},
    session::{Profile, Record, Session},
};
use anyhow::Context;
use axum::http::{HeaderMap, StatusCode};
use serde_json::json;
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::{Mutex, OwnedMutexGuard, RwLock};
pub type Shared = Arc<Store>;
pub struct Store {
    pub access: Access,
    pub dir: PathBuf,
    pub proxy: SocketAddr,
    pub sessions: RwLock<BTreeMap<String, Arc<Mutex<Session>>>>,
    _lock: std::fs::File,
}
pub fn io_error() -> Error {
    Error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "failed to persist session metadata",
    )
}
impl Store {
    pub async fn load(access: Access, dir: PathBuf, proxy: SocketAddr) -> anyhow::Result<Shared> {
        if !dir.exists() {
            tokio::fs::create_dir_all(&dir).await?;
        }
        let lock = std::fs::File::create(dir.join("service.lock"))?;
        lock.try_lock()
            .context("another service instance owns this data directory")?;
        let configs = dir.join("sessions");
        tokio::fs::create_dir_all(&configs).await?;
        let mut files = tokio::fs::read_dir(configs).await?;
        let mut sessions = BTreeMap::new();
        while let Some(f) = files.next_entry().await? {
            let path = f.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let val: serde_json::Value = serde_json::from_slice(&tokio::fs::read(&path).await?)?;
            let profile: Profile = serde_json::from_value(val["profile"].clone())?;
            profile.validate().map_err(|e| anyhow::anyhow!(e.1))?;
            anyhow::ensure!(
                path.file_stem().and_then(|s| s.to_str()) == Some(&profile.id),
                "profile filename mismatch"
            );
            let record: Record = serde_json::from_value(val["record"].clone())?;
            sessions.insert(
                profile.id.clone(),
                Arc::new(Mutex::new(Session::new(profile, record))),
            );
        }
        Ok(Arc::new(Self {
            access,
            dir,
            proxy,
            sessions: RwLock::new(sessions),
            _lock: lock,
        }))
    }
    pub async fn save(&self, s: &Session) -> Result<()> {
        let path = self
            .dir
            .join("sessions")
            .join(format!("{}.json", s.profile.id));
        let bytes = json!({"profile":s.profile,"record":s.record})
            .to_string()
            .into_bytes();
        atomic_write(&path, bytes).await.map_err(|_| io_error())
    }
    pub async fn create(&self, profile: Profile) -> Result<crate::session::View> {
        profile.validate()?;
        let mut sessions = self.sessions.write().await;
        if sessions.contains_key(&profile.id) {
            return Err(Error(StatusCode::CONFLICT, "profile already exists"));
        }
        let mut session = Session::new(profile, Record::default());
        self.save(&session).await?;
        let view = session.view();
        sessions.insert(session.profile.id.clone(), Arc::new(Mutex::new(session)));
        Ok(view)
    }
    pub async fn get(&self, h: &HeaderMap, id: &str) -> Result<OwnedMutexGuard<Session>> {
        let p = self.access.auth(h)?;
        let nf = || Error(StatusCode::NOT_FOUND, "profile unavailable");
        if !p.allowed(id) {
            return Err(nf());
        }
        let handle = self.sessions.read().await.get(id).cloned().ok_or_else(nf)?;
        Ok(handle.lock_owned().await)
    }
}
async fn atomic_write(path: &Path, bytes: Vec<u8>) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;
    let tmp = path.with_extension("tmp");
    let mut f = tokio::fs::File::create(&tmp).await?;
    f.write_all(&bytes).await?;
    f.sync_all().await?;
    drop(f);
    tokio::fs::rename(tmp, path).await?;
    tokio::fs::File::open(path.parent().expect("session directory"))
        .await?
        .sync_all()
        .await
}
pub fn lease_header(h: &HeaderMap) -> Result<&str> {
    h.get("x-session-lease")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| bad("X-Session-Lease required"))
}
