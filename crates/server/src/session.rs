use crate::{
    access::{Result, bad, stale},
    browser::{Browser, Page},
    desktop::Desktop,
    egress,
};
use serde::{Deserialize, Serialize};
use std::{
    net::SocketAddr,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub label: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_url: Option<String>,
    #[serde(default)]
    pub refresh_seconds: u64,
    #[serde(default)]
    pub ready_selector: String,
    #[serde(default)]
    pub programmatic: bool,
}
impl Profile {
    pub fn validate(&self) -> Result<()> {
        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        {
            return Err(bad(
                "id requires 1 to 64 lowercase letters, digits or hyphens",
            ));
        }
        if self.label.trim().is_empty() || self.label.len() > 100 {
            return Err(bad("provide a label up to 100 bytes"));
        }
        if self.refresh_seconds > 0
            && (self.refresh_seconds < 30 || self.ready_selector.trim().is_empty())
        {
            return Err(bad(
                "scheduled checks require a ready selector and interval of at least 30 seconds",
            ));
        }
        if self.url.len() > 2048 || self.ready_selector.len() > 1024 {
            return Err(bad("URL or ready selector too long"));
        }
        let site = egress::website(&self.url).map_err(bad)?;
        if let Some(check) = &self.check_url {
            let check_url = egress::website(check).map_err(bad)?;
            if check.len() > 2048 || check_url.origin() != site.origin() {
                return Err(bad("check URL must stay on the profile's origin"));
            }
        }
        Ok(())
    }
    pub fn check_url(&self) -> &str {
        self.check_url.as_deref().unwrap_or(&self.url)
    }
    pub fn origin(&self) -> String {
        url::Url::parse(&self.url)
            .expect("validated profile URL")
            .origin()
            .ascii_serialization()
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Record {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provisioned_by: Option<String>,
    pub last_checked: Option<u64>,
    pub last_synced: Option<u64>,
    #[serde(default)]
    pub needs_sign_in: bool,
    #[serde(default)]
    pub error: bool,
    #[serde(default)]
    pub notification: Option<String>,
    #[serde(default)]
    pub notify_after: u64,
}
impl Record {
    pub fn challenge(&mut self) {
        if !self.needs_sign_in {
            self.notification = Some(Uuid::new_v4().to_string());
            self.notify_after = 0;
        }
        self.needs_sign_in = true;
    }
}
pub struct Lease {
    pub id: String,
    pub user: String,
    pub human: bool,
    pub desktop: Option<Desktop>,
    until: Instant,
    max: Instant,
}
#[derive(Serialize)]
pub struct Receipt {
    pub lease_id: String,
    expires_at: u64,
    max_until: u64,
}
impl Lease {
    pub fn new(user: &str, human: bool) -> Self {
        let start = Instant::now();
        let max = start + Duration::from_secs(if human { 1800 } else { 3600 });
        Self {
            id: Uuid::new_v4().to_string(),
            user: user.to_owned(),
            human,
            desktop: None,
            until: start + Duration::from_secs(90),
            max,
        }
    }
    pub fn valid(&self) -> bool {
        Instant::now() < self.until
    }
    pub fn remaining(&self) -> Duration {
        self.until.saturating_duration_since(Instant::now())
    }
    pub fn renew(&mut self) {
        self.until = (Instant::now() + Duration::from_secs(90)).min(self.max)
    }
    pub fn receipt(&self) -> Receipt {
        let at = Instant::now();
        let stamp = now();
        Receipt {
            lease_id: self.id.clone(),
            expires_at: stamp + self.until.saturating_duration_since(at).as_secs(),
            max_until: stamp + self.max.saturating_duration_since(at).as_secs(),
        }
    }
}
#[derive(Serialize)]
pub struct View {
    #[serde(flatten)]
    pub profile: Profile,
    pub status: &'static str,
    pub controller: Option<String>,
    pub last_checked: Option<u64>,
    pub last_synced: Option<u64>,
}
pub struct Session {
    pub profile: Profile,
    pub record: Record,
    pub lease: Option<Lease>,
    pub browser: Option<Browser>,
    pub thumb: Option<(Instant, axum::body::Bytes)>,
    pub last_used: Instant,
}
impl Session {
    pub fn new(profile: Profile, record: Record) -> Self {
        Self {
            profile,
            record,
            lease: None,
            browser: None,
            thumb: None,
            last_used: Instant::now(),
        }
    }
    pub fn expire(&mut self) {
        if self.lease.as_ref().is_some_and(|l| !l.valid()) {
            self.lease = None;
            self.thumb = None;
        }
    }
    pub fn lease(&mut self, user: &str, id: &str) -> Result<&mut Lease> {
        self.expire();
        self.lease
            .as_mut()
            .filter(|l| l.user == user && l.id == id)
            .ok_or_else(stale)
    }
    pub async fn open(&mut self, dir: &Path, proxy: SocketAddr) -> anyhow::Result<&Browser> {
        self.last_used = Instant::now();
        if self.browser.as_mut().is_some_and(|b| !b.alive())
            && let Some(browser) = self.browser.take()
        {
            browser.close().await;
            self.thumb = None;
        }
        if self.browser.is_none() {
            let browser = Browser::launch_profile(
                &dir.join("profiles").join(&self.profile.id),
                proxy,
                self.profile.programmatic,
            )
            .await?;
            if let Err(e) = browser.navigate(&self.profile.url).await {
                browser.close().await;
                return Err(e);
            }
            self.browser = Some(browser);
        }
        Ok(self.browser.as_ref().expect("browser started"))
    }
    pub fn protected_page(&self, p: &Page) -> bool {
        !p.challenge
            && egress::website(&p.url)
                .is_ok_and(|u| u.origin().ascii_serialization() == self.profile.origin())
    }
    pub fn view(&mut self) -> View {
        self.expire();
        let status = if self.lease.as_ref().is_some_and(|l| l.human) {
            "private"
        } else if self.record.needs_sign_in {
            "needs_sign_in"
        } else if self.record.error {
            "error"
        } else if self.lease.is_some() {
            "active"
        } else {
            "idle"
        };
        View {
            profile: self.profile.clone(),
            status,
            controller: self.lease.as_ref().map(|l| l.user.clone()),
            last_checked: self.record.last_checked,
            last_synced: self.record.last_synced,
        }
    }
    pub fn due(&mut self, time: u64) -> bool {
        self.expire();
        self.lease.is_none()
            && !self.record.needs_sign_in
            && self.profile.refresh_seconds > 0
            && self
                .record
                .last_checked
                .is_none_or(|t| time.saturating_sub(t) >= self.profile.refresh_seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn profile() -> Profile {
        Profile {
            id: "demo".into(),
            label: "Demo".into(),
            url: "https://example.org".into(),
            check_url: None,
            refresh_seconds: 30,
            ready_selector: "main".into(),
            programmatic: false,
        }
    }
    #[test]
    fn fencing_and_timeouts() {
        let mut s = Session::new(profile(), Record::default());
        s.lease = Some(Lease::new("one", false));
        let receipt = s.lease.as_ref().unwrap().receipt();
        assert!(s.lease("two", &receipt.lease_id).is_err());
        assert!(s.lease("one", "invalid").is_err());
        assert!(!s.due(now()));
        let lease = s.lease("one", &receipt.lease_id).unwrap();
        lease.max = Instant::now();
        lease.renew();
        assert!(s.due(now()));
        assert!(s.lease("one", &receipt.lease_id).is_err());
        s.lease = Some(Lease::new("two", true));
        assert_eq!(s.view().status, "private");
        assert!(s.lease("two", &receipt.lease_id).is_err());
    }
    #[test]
    fn validates_schedule_and_profile_path() {
        let mut p = profile();
        assert!(p.validate().is_ok());
        p.id = "../a".into();
        assert!(p.validate().is_err());
        p = profile();
        p.refresh_seconds = 15;
        assert!(p.validate().is_err());
        p = profile();
        p.ready_selector.clear();
        assert!(p.validate().is_err());
        p.refresh_seconds = 0;
        assert!(p.validate().is_ok());
    }
}
