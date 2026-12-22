use crate::{
    access::{Access, Error, Principal, Result, bad},
    session::{Profile, Record, Session, Thumbnail, View, now},
};
use anyhow::Context;
use axum::{
    body::Bytes,
    http::{HeaderMap, StatusCode},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::UNIX_EPOCH,
};
use tokio::sync::{Mutex, OwnedMutexGuard, RwLock, Semaphore};
pub type Shared = Arc<Store>;
pub struct Store {
    pub access: Access,
    pub audit: crate::audit::Audit,
    pub dir: PathBuf,
    pub proxy: SocketAddr,
    pub sign_in_base: Option<url::Url>,
    pub sessions: RwLock<BTreeMap<String, Entry>>,
    pub schedule_verifications: Semaphore,
    _lock: std::fs::File,
}
pub struct Entry {
    pub owner: Option<String>,
    pub session: Arc<Mutex<Session>>,
}
impl Entry {
    fn new(session: Session) -> Self {
        Self {
            owner: session.record.provisioned_by.clone(),
            session: Arc::new(Mutex::new(session)),
        }
    }
}
pub fn io_error() -> Error {
    Error::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "failed to persist session metadata",
    )
}
impl Store {
    pub async fn load(
        access: Access,
        dir: PathBuf,
        proxy: SocketAddr,
        sign_in_base: Option<url::Url>,
    ) -> anyhow::Result<Shared> {
        if !dir.exists() {
            tokio::fs::create_dir_all(&dir).await?;
        }
        let lock = std::fs::File::create(dir.join("service.lock"))?;
        lock.try_lock()
            .context("another service instance owns this data directory")?;
        let configs = dir.join("sessions");
        tokio::fs::create_dir_all(&configs).await?;
        let thumbnails = dir.join("thumbnails");
        tokio::fs::create_dir_all(&thumbnails).await?;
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
            let mut session = Session::new(profile, record);
            session.thumb =
                load_thumbnail(&thumbnails.join(format!("{}.png", session.profile.id))).await;
            sessions.insert(session.profile.id.clone(), Entry::new(session));
        }
        Ok(Arc::new(Self {
            access,
            audit: crate::audit::Audit::open(&dir.join("audit.sqlite"))
                .context("could not open session audit history")?,
            dir,
            proxy,
            sign_in_base,
            sessions: RwLock::new(sessions),
            schedule_verifications: Semaphore::new(2),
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
    pub async fn save_thumbnail(&self, id: &str, bytes: &[u8]) -> u64 {
        let path = self.dir.join("thumbnails").join(format!("{id}.png"));
        if atomic_write(&path, bytes.to_vec()).await.is_err() {
            eprintln!("could not persist thumbnail for {id}");
        }
        now()
    }
    pub async fn create(
        &self,
        profile: Profile,
        provisioner: Option<&Principal>,
    ) -> Result<(bool, View)> {
        profile.validate()?;
        let mut sessions = self.sessions.write().await;
        if let Some(existing) = sessions.get(&profile.id) {
            if provisioner.is_some_and(|p| existing.owner.as_deref() == Some(&p.name)) {
                let handle = existing.session.clone();
                drop(sessions);
                let mut existing = handle.lock().await;
                if existing.profile.url == profile.url {
                    require_active(&existing.record)?;
                    return Ok((false, existing.view()));
                }
            }
            return Err(Error::new(StatusCode::CONFLICT, "profile already exists"));
        }
        let mut session = Session::new(
            profile,
            Record {
                provisioned_by: provisioner.map(|p| p.name.clone()),
                needs_sign_in: provisioner.is_some(),
                ..Record::default()
            },
        );
        self.save(&session).await?;
        let view = session.view();
        sessions.insert(session.profile.id.clone(), Entry::new(session));
        Ok((true, view))
    }
    pub async fn get(&self, h: &HeaderMap, id: &str) -> Result<OwnedMutexGuard<Session>> {
        let session = self.get_any(h, id).await?;
        require_active(&session.record)?;
        Ok(session)
    }
    pub async fn get_any(&self, h: &HeaderMap, id: &str) -> Result<OwnedMutexGuard<Session>> {
        let p = self.access.auth(h)?;
        let nf = || Error::new(StatusCode::NOT_FOUND, "profile unavailable");
        let handle = self
            .sessions
            .read()
            .await
            .get(id)
            .filter(|entry| p.allowed(id, entry.owner.as_deref()))
            .map(|entry| entry.session.clone())
            .ok_or_else(nf)?;
        Ok(handle.lock_owned().await)
    }
}
fn require_active(record: &Record) -> Result<()> {
    if record.archived {
        return Err(Error::new(StatusCode::LOCKED, "session is archived"));
    }
    if record.paused {
        return Err(Error::new(StatusCode::LOCKED, "session is paused"));
    }
    Ok(())
}
async fn load_thumbnail(path: &Path) -> Option<Thumbnail> {
    let bytes = tokio::fs::read(path).await.ok()?;
    if bytes.is_empty() {
        return None;
    }
    let captured = tokio::fs::metadata(path)
        .await
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or_else(now);
    Some(Thumbnail {
        captured,
        cached_at: None,
        bytes: Bytes::from(bytes),
    })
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
