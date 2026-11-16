//! Service account (access key) operations of the IAM adapter.
use s3lite_time::Timestamp;
use super::iam::{root_access_key, IamSysBackend};
use super::iam_authz::{policy_json, OWNER_POLICY};
use s3lite_api::cmd::{app, hasSpaceBE, newServiceAccountOpts, parseSessionPolicyStrictBytes, updateServiceAccountOpts};
use s3lite_console::console::backend::{BackendError, BackendResult};
use s3lite_console::console::iam_port::{Creds, NewSvcAccount, SvcAccountEntry, SvcAccountUpdate};
use s3lite_api::internal::auth;
use s3lite_api::pkg::policy;
use chrono::{DateTime, SecondsFormat, Timelike, Utc};

/// NO_EXPIRY is how the console reports an access key that never expires.
const NO_EXPIRY: &str = "1970-01-01T00:00:00Z";

fn expiry_text(t: &Timestamp) -> String {
    if t.timestamp() <= 0 {
        return NO_EXPIRY.to_string();
    }
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// parse_expiry reads an RFC 3339 instant (empty = none; truncated to the second).
fn parse_expiry(s: &str) -> BackendResult<Option<Timestamp>> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    let t = DateTime::parse_from_rfc3339(s.trim()).map_err(|_| BackendError::bad_request("invalid expiry, an RFC 3339 date is required"))?;
    let t = t.with_timezone(&Utc);
    Ok(Some(Timestamp(t.with_nanosecond(0).unwrap_or(t))))
}

/// parse_session_policy parses a session policy document (empty/"null" = none).
fn parse_session_policy(doc: &str) -> BackendResult<Option<policy::Policy>> {
    let doc = doc.trim();
    if doc.is_empty() || doc == "null" {
        return Ok(None);
    }
    parseSessionPolicyStrictBytes(doc.as_bytes()).map(Some).map_err(|e| BackendError::bad_request(e.to_string()))
}

fn entry_of(c: &auth::Credentials) -> SvcAccountEntry {
    SvcAccountEntry {
        access_key: c.AccessKey.clone(),
        parent: c.ParentUser.clone(),
        name: c.Name.clone(),
        description: c.Description.clone(),
        expiration: expiry_text(&c.Expiration),
        status: c.Status.clone(),
        implied_policy: c.IsImpliedPolicy(),
        ..Default::default()
    }
}

impl IamSysBackend {
    pub(super) async fn svc_list(&self, parent: &str) -> BackendResult<Vec<SvcAccountEntry>> {
        let all = app().iam.iam_sys.ListServiceAccounts(&self.ctx, parent).await.map_err(|e| self.err(&e))?;
        let mut out: Vec<SvcAccountEntry> = all.iter().map(entry_of).collect();
        out.sort_by(|a, b| a.access_key.cmp(&b.access_key));
        Ok(out)
    }

    pub(super) async fn svc_get(&self, access_key: &str) -> BackendResult<SvcAccountEntry> {
        let (cred, session) = app().iam.iam_sys.GetServiceAccount(&self.ctx, access_key).await.map_err(|e| self.err(&e))?;
        let mut entry = entry_of(&cred);
        entry.implied_policy = session.as_ref().map_or(true, |p| p.Version.is_empty() && p.Statements.is_empty());
        entry.policy = match session {
            Some(p) if !entry.implied_policy => policy_json(&p)?,
            _ => self.parent_policy(&cred.ParentUser).await?,
        };
        Ok(entry)
    }

    /// parent_policy is the effective policy of the parent of an access key (the root user has everything).
    async fn parent_policy(&self, parent: &str) -> BackendResult<String> {
        if parent == root_access_key() {
            return Ok(OWNER_POLICY.to_string());
        }
        policy_json(&self.combined_policy(parent).await?)
    }

    /// check_parent requires the parent of a new access key to be the root user or a regular user.
    async fn check_parent(&self, parent: &str) -> BackendResult<()> {
        let (u, ok) = app().iam.iam_sys.GetUser(&self.ctx, parent).await;
        let regular = ok && !u.Credentials.IsTemp() && !u.Credentials.IsServiceAccount();
        if parent == root_access_key() || regular {
            return Ok(());
        }
        Err(BackendError::not_found(format!("the specified target user {} does not exist", parent)))
    }

    pub(super) async fn svc_create(&self, req: &NewSvcAccount) -> BackendResult<Creds> {
        if hasSpaceBE(&req.access_key) {
            return Err(BackendError::bad_request("the access key must not start or end with spaces"));
        }
        self.check_parent(&req.parent).await?;
        let opts = newServiceAccountOpts {
            sessionPolicy: parse_session_policy(&req.policy)?,
            accessKey: req.access_key.clone(),
            secretKey: req.secret_key.clone(),
            name: req.name.clone(),
            description: req.description.clone(),
            expiration: parse_expiry(&req.expiry)?,
            claims: serde_json::Map::new(),
            ..Default::default()
        };
        let groups = if req.parent == root_access_key() { Vec::new() } else { self.groups_of(&req.parent).await };
        let (cred, _) = app().iam.iam_sys.NewServiceAccount(&self.ctx, &req.parent, groups, opts).await.map_err(|e| self.err(&e))?;
        Ok(Creds { access_key: cred.AccessKey.clone(), secret_key: cred.SecretKey.clone() })
    }

    pub(super) async fn svc_update(&self, access_key: &str, req: &SvcAccountUpdate) -> BackendResult<()> {
        let current = app().iam.iam_sys.GetServiceAccount(&self.ctx, access_key).await.map_err(|e| self.err(&e))?.0;
        let opts = updateServiceAccountOpts {
            sessionPolicy: parse_session_policy(&req.policy)?,
            secretKey: req.secret_key.clone(),
            status: req.status.clone(),
            name: req.name.clone(),
            description: req.description.clone(),
            expiration: parse_expiry(&req.expiry)?,
            parentUser: current.ParentUser.clone(),
        };
        app().iam.iam_sys.UpdateServiceAccount(&self.ctx, access_key, opts).await.map(|_| ()).map_err(|e| self.err(&e))
    }

    /// svc_parent reads the owner of a stored service account (disabled and expired ones included).
    pub(super) fn svc_parent(&self, access_key: &str) -> BackendResult<String> {
        let (u, ok) = app().iam.iam_sys.store().GetUser(access_key);
        if !ok || !u.Credentials.IsServiceAccount() {
            return Err(BackendError::not_found("the specified service account does not exist"));
        }
        Ok(u.Credentials.ParentUser.clone())
    }

    pub(super) async fn svc_delete(&self, access_key: &str) -> BackendResult<()> {
        self.svc_parent(access_key)?;
        app().iam.iam_sys.DeleteServiceAccount(&self.ctx, access_key, true).await.map_err(|e| self.err(&e))
    }
}
