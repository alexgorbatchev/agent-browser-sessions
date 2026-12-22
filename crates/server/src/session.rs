use crate::{
    access::{Result, bad, stale},
    browser::{Browser, Page},
    desktop::Desktop,
    egress,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;
use tokio::sync::watch;
use uuid::Uuid;

pub const WATCH_TTL: Duration = Duration::from_secs(90);
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn default_true() -> bool {
    true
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
    #[serde(default = "default_true")]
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    pub last_checked: Option<u64>,
    pub last_synced: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_refreshed: Option<u64>,
    #[serde(default)]
    pub needs_sign_in: bool,
    #[serde(default)]
    pub error: bool,
    #[serde(default)]
    pub check_verified: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recheck_after_control: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_after_resume: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check_result: Option<String>,
    #[serde(default)]
    pub notification: Option<String>,
    #[serde(default)]
    pub notify_after: u64,
}
impl Record {
    pub fn stopped(&self) -> bool {
        self.paused || self.archived
    }

    pub fn checked(&mut self, at: u64) {
        self.last_checked = Some(at);
        self.check_after_resume = false;
    }

    pub fn challenge(&mut self) {
        if !self.needs_sign_in {
            self.notification = Some(Uuid::new_v4().to_string());
            self.notify_after = 0;
        }
        self.needs_sign_in = true;
        self.recheck_after_control = false;
    }
}
pub struct Lease {
    pub id: String,
    pub user: String,
    pub human: bool,
    pub desktop: Option<Desktop>,
    mobile_generation: watch::Sender<u64>,
    view_token: Option<String>,
    until: Instant,
    max: Instant,
}
#[derive(Serialize)]
pub struct Receipt {
    pub lease_id: String,
    expires_at: u64,
    max_until: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_url: Option<String>,
}
impl Lease {
    pub fn new(user: &str, human: bool) -> Self {
        let start = Instant::now();
        let max = start + Duration::from_secs(if human { 1800 } else { 3600 });
        let view_token =
            (!human).then(|| format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()));
        Self {
            id: Uuid::new_v4().to_string(),
            user: user.to_owned(),
            human,
            desktop: None,
            mobile_generation: watch::channel(0).0,
            view_token,
            until: start + Duration::from_secs(90),
            max,
        }
    }
    pub fn claim_mobile(&mut self) -> (u64, watch::Receiver<u64>) {
        let next = self.mobile_generation.borrow().wrapping_add(1);
        self.mobile_generation.send_replace(next);
        (next, self.mobile_generation.subscribe())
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
    pub fn matches_view_token(&self, candidate: &str) -> bool {
        !self.human
            && self.valid()
            && self
                .view_token
                .as_deref()
                .is_some_and(|token| bool::from(token.as_bytes().ct_eq(candidate.as_bytes())))
    }
    pub fn receipt(&self, frame_url: Option<String>) -> Receipt {
        let at = Instant::now();
        let stamp = now();
        Receipt {
            lease_id: self.id.clone(),
            expires_at: stamp + self.until.saturating_duration_since(at).as_secs(),
            max_until: stamp + self.max.saturating_duration_since(at).as_secs(),
            view_token: self.view_token.clone(),
            frame_url: self.view_token.as_ref().and(frame_url),
        }
    }
}
struct WatchTicket {
    id: String,
    user: String,
    operator: bool,
    until: watch::Sender<Instant>,
}

#[derive(Serialize)]
pub struct View {
    #[serde(flatten)]
    pub profile: Profile,
    pub status: &'static str,
    pub paused: bool,
    pub archived: bool,
    pub controller: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease_expires_at: Option<u64>,
    pub last_checked: Option<u64>,
    pub last_synced: Option<u64>,
    pub last_refreshed: Option<u64>,
    pub browser_running: bool,
    pub control_mode: &'static str,
    pub sign_in_state: &'static str,
    pub check_state: &'static str,
    pub check_verified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_check_result: Option<String>,
}
pub struct Thumbnail {
    pub captured: u64,
    pub cached_at: Option<Instant>,
    pub bytes: axum::body::Bytes,
}
pub struct Session {
    pub profile: Profile,
    pub record: Record,
    pub lease: Option<Lease>,
    pub browser: Option<Browser>,
    pub watch_desktop: Option<Desktop>,
    watch_tickets: Vec<WatchTicket>,
    pub thumb: Option<Thumbnail>,
    pub opened_at: Option<Instant>,
    pub wake_captured: bool,
    pub last_used: Instant,
}
impl Session {
    pub fn new(profile: Profile, record: Record) -> Self {
        Self {
            profile,
            record,
            lease: None,
            browser: None,
            watch_desktop: None,
            watch_tickets: Vec::new(),
            thumb: None,
            opened_at: None,
            wake_captured: false,
            last_used: Instant::now(),
        }
    }
    pub fn set_thumb(&mut self, captured: u64, bytes: axum::body::Bytes) {
        self.thumb = Some(Thumbnail {
            captured,
            cached_at: Some(Instant::now()),
            bytes,
        });
    }
    pub fn invalidate_thumb(&mut self) {
        if let Some(thumb) = &mut self.thumb {
            thumb.cached_at = None;
        }
    }
    pub fn expire(&mut self) {
        if self.lease.as_ref().is_some_and(|l| !l.valid()) {
            self.lease = None;
            self.invalidate_thumb();
        }
    }
    pub fn issue_watch_ticket(
        &mut self,
        user: &str,
        operator: bool,
        existing: Option<&str>,
    ) -> String {
        self.prune_watch_tickets();
        let until = Instant::now() + WATCH_TTL;
        if let Some(current) = existing
            && let Some(ticket) = self.watch_tickets.iter().find(|ticket| {
                ticket.operator == operator
                    && ticket.user == user
                    && bool::from(ticket.id.as_bytes().ct_eq(current.as_bytes()))
            })
        {
            ticket.until.send_replace(until);
            return ticket.id.clone();
        }
        if self.watch_tickets.len() >= 16 {
            self.watch_tickets.remove(0);
        }
        let id = Uuid::new_v4().to_string();
        self.watch_tickets.push(WatchTicket {
            id: id.clone(),
            user: user.to_owned(),
            operator,
            until: watch::channel(until).0,
        });
        id
    }
    pub fn authorize_watch_ticket(
        &self,
        key: &str,
    ) -> Option<(bool, &str, watch::Receiver<Instant>)> {
        let ticket = self
            .watch_tickets
            .iter()
            .find(|ticket| bool::from(ticket.id.as_bytes().ct_eq(key.as_bytes())))?;
        Some((ticket.operator, &ticket.user, ticket.until.subscribe()))
    }
    pub fn has_watchers(&self) -> bool {
        !self.watch_tickets.is_empty()
    }
    pub fn prune_watch_tickets(&mut self) {
        let now = Instant::now();
        self.watch_tickets
            .retain(|ticket| *ticket.until.borrow() > now);
        if !self.has_watchers() {
            self.watch_desktop = None;
        }
    }
    pub async fn stop_watchers(&mut self, operator_only: bool) {
        if operator_only {
            self.watch_tickets.retain(|ticket| ticket.operator);
        } else {
            self.watch_tickets.clear();
        }
        if let Some(mut desktop) = self.watch_desktop.take() {
            desktop.stop().await;
        }
    }
    pub fn lease(&mut self, user: &str, id: &str) -> Result<&mut Lease> {
        self.expire();
        self.lease
            .as_mut()
            .filter(|l| l.user == user && l.id == id)
            .ok_or_else(stale)
    }
    pub async fn open(&mut self, st: &crate::store::Store) -> anyhow::Result<&Browser> {
        self.last_used = Instant::now();
        if self.browser.as_mut().is_some_and(|b| !b.alive())
            && let Some(browser) = self.browser.take()
        {
            browser.close().await;
            st.audit
                .browser_event(&self.profile.id, "Previous browser was no longer running")
                .await;
            self.opened_at = None;
            self.invalidate_thumb();
        }
        if self.browser.is_none() {
            let browser = Browser::launch_profile(
                &st.dir.join("profiles").join(&self.profile.id),
                st.proxy,
                self.profile.programmatic,
            )
            .await?;
            if let Err(e) = browser.navigate(&self.profile.url).await {
                browser.close().await;
                return Err(e);
            }
            self.browser = Some(browser);
            st.audit
                .browser_event(&self.profile.id, "Browser started")
                .await;
            self.opened_at = Some(Instant::now());
            self.wake_captured = false;
            self.invalidate_thumb();
        }
        Ok(self.browser.as_ref().expect("browser started"))
    }
    pub fn on_site(&self, p: &Page) -> bool {
        egress::website(&p.url)
            .is_ok_and(|u| u.origin().ascii_serialization() == self.profile.origin())
    }
    pub fn view(&mut self) -> View {
        self.expire();
        let human = self.lease.as_ref().is_some_and(|l| l.human);
        let status = if self.record.archived {
            "archived"
        } else if self.record.paused {
            "paused"
        } else if human {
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
        let control_mode = if human {
            "private"
        } else if self.lease.is_some() {
            "agent"
        } else {
            "none"
        };
        let sign_in_state = if self.record.stopped() {
            "unknown"
        } else if self.record.needs_sign_in {
            "needs_sign_in"
        } else if self.record.check_verified {
            if !self.record.error
                && !self.record.check_after_resume
                && self.record.last_synced.is_some()
                && self.record.last_check_result.as_deref() != Some("failed")
            {
                "verified"
            } else {
                "pending_verification"
            }
        } else {
            "unverified"
        };
        let check_state = if self.profile.refresh_seconds > 0 && !self.record.stopped() {
            if self.lease.is_some() {
                "paused_for_control"
            } else {
                "active"
            }
        } else if !self.profile.ready_selector.is_empty() {
            "paused"
        } else {
            "unconfigured"
        };
        View {
            profile: self.profile.clone(),
            status,
            paused: self.record.paused,
            archived: self.record.archived,
            controller: self.lease.as_ref().map(|l| l.user.clone()),
            lease_expires_at: self.lease.as_ref().map(|l| now() + l.remaining().as_secs()),
            last_checked: self.record.last_checked,
            last_synced: self.record.last_synced,
            last_refreshed: self.record.last_refreshed,
            browser_running: self.browser.is_some(),
            control_mode,
            sign_in_state,
            check_state,
            check_verified: self.record.check_verified,
            last_check_result: self.record.last_check_result.clone(),
        }
    }
    pub fn due(&mut self, time: u64) -> bool {
        self.expire();
        self.lease.is_none()
            && self.profile.refresh_seconds > 0
            && (self.record.check_after_resume
                || self
                    .record
                    .last_checked
                    .is_none_or(|t| time.saturating_sub(t) >= self.profile.refresh_seconds))
    }
    pub fn needs_recovery_check(&mut self) -> bool {
        self.expire();
        self.lease.is_none()
            && self.record.needs_sign_in
            && self.record.recheck_after_control
            && self.record.check_verified
            && !self.profile.ready_selector.is_empty()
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
        let receipt = s.lease.as_ref().unwrap().receipt(Some(
            "https://sessions.example/api/sessions/demo/frame".into(),
        ));
        let view_token = receipt.view_token.as_deref().unwrap();
        assert_eq!(
            receipt.frame_url.as_deref(),
            Some("https://sessions.example/api/sessions/demo/frame")
        );
        assert!(s.lease.as_ref().unwrap().matches_view_token(view_token));
        assert!(!s.lease.as_ref().unwrap().matches_view_token("wrong"));
        assert!(s.lease("two", &receipt.lease_id).is_err());
        assert!(s.lease("one", "invalid").is_err());
        assert!(!s.due(now()));
        let lease = s.lease("one", &receipt.lease_id).unwrap();
        lease.max = Instant::now();
        lease.renew();
        assert!(!lease.matches_view_token(view_token));
        assert!(s.due(now()));
        s.record.needs_sign_in = true;
        assert!(
            s.due(now()),
            "a pending sign-in keeps the selector check running"
        );
        s.record.needs_sign_in = false;
        assert!(s.lease("one", &receipt.lease_id).is_err());
        s.lease = Some(Lease::new("two", true));
        let human_receipt = s.lease.as_ref().unwrap().receipt(Some(
            "https://sessions.example/api/sessions/demo/frame".into(),
        ));
        assert!(human_receipt.view_token.is_none() && human_receipt.frame_url.is_none());
        assert!(!s.lease.as_ref().unwrap().matches_view_token(view_token));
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
    #[tokio::test]
    async fn view_reports_explicit_sign_in_check_and_watch_states() {
        let mut s = Session::new(
            Profile {
                id: "demo".into(),
                label: "Demo".into(),
                url: "https://example.org".into(),
                check_url: None,
                refresh_seconds: 0,
                ready_selector: String::new(),
                programmatic: false,
            },
            Record::default(),
        );
        let initial = s.view();
        assert_eq!(initial.control_mode, "none");
        assert_eq!(initial.sign_in_state, "unverified");
        assert_eq!(initial.check_state, "unconfigured");
        assert!(!initial.browser_running);

        s.profile.ready_selector = "#account".into();
        assert_eq!(s.view().check_state, "paused");

        s.profile.refresh_seconds = 900;
        s.record.check_verified = true;
        assert_eq!(s.view().sign_in_state, "pending_verification");
        assert_eq!(s.view().check_state, "active");

        s.record.last_synced = Some(now());
        assert_eq!(s.view().sign_in_state, "verified");

        s.record.needs_sign_in = true;
        assert!(!s.needs_recovery_check());
        s.record.recheck_after_control = true;
        assert!(s.needs_recovery_check());
        assert_eq!(s.view().sign_in_state, "needs_sign_in");
        assert_eq!(s.view().check_state, "active");

        s.lease = Some(Lease::new("operator", true));
        assert!(!s.needs_recovery_check());
        let private_view = s.view();
        assert!(private_view.lease_expires_at.is_some());
        assert_eq!(private_view.control_mode, "private");
        assert_eq!(private_view.sign_in_state, "needs_sign_in");
        assert_eq!(private_view.check_state, "paused_for_control");

        s.lease = Some(Lease::new("agent", false));
        assert_eq!(s.view().control_mode, "agent");

        let op_ticket = s.issue_watch_ticket("operator", true, None);
        assert_eq!(
            s.issue_watch_ticket("operator", true, Some(&op_ticket)),
            op_ticket
        );
        let agent_ticket = s.issue_watch_ticket("agent", false, None);
        let (operator, user, agent_validity) = s.authorize_watch_ticket(&agent_ticket).unwrap();
        assert!(!operator);
        assert_eq!(user, "agent");
        assert!(s.authorize_watch_ticket(&op_ticket).unwrap().0);
        assert!(s.authorize_watch_ticket("unknown").is_none());
        assert_eq!(
            s.issue_watch_ticket("agent", false, Some(&agent_ticket)),
            agent_ticket
        );
        assert!(agent_validity.has_changed().unwrap());
        for _ in 0..18 {
            s.issue_watch_ticket("agent", false, None);
        }
        assert!(s.watch_tickets.len() <= 16);
        let op_ticket = s.issue_watch_ticket("operator", true, None);
        s.stop_watchers(true).await;
        assert!(s.authorize_watch_ticket(&op_ticket).unwrap().0);
        assert!(agent_validity.has_changed().is_err());
        assert_eq!(s.watch_tickets.len(), 1);
        s.stop_watchers(false).await;
        assert!(s.watch_tickets.is_empty());
    }
}
