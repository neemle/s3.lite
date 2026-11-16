//! User operations of the IAM adapter.
use s3lite_api::cmd::app;
use super::iam::{root_access_key, IamSysBackend};
use super::iam_authz::policy_json;
use s3lite_console::console::backend::{BackendError, BackendResult};
use s3lite_console::console::iam_port::{NewUser, UserEntry};
use s3lite_api::madmin;

/// csv splits a comma separated policy list.
pub(super) fn csv(s: &str) -> Vec<String> {
    s.split(',').map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect()
}

fn user_entry(name: &str, info: &madmin::UserInfo) -> UserEntry {
    let mut groups = info.MemberOf.clone();
    groups.sort();
    UserEntry {
        access_key: name.to_string(),
        status: if info.Status == madmin::AccountDisabled { "disabled" } else { "enabled" }.to_string(),
        policies: csv(&info.PolicyName),
        groups,
    }
}

fn missing(items: &[String], have: &[String]) -> Vec<String> {
    items.iter().filter(|i| !have.contains(i)).cloned().collect()
}

impl IamSysBackend {
    pub(super) async fn users_list(&self) -> BackendResult<Vec<UserEntry>> {
        let all = app().iam.iam_sys.ListUsers(&self.ctx).await.map_err(|e| self.err(&e))?;
        let mut users: Vec<UserEntry> = all.iter().map(|(k, v)| user_entry(k, v)).collect();
        users.sort_by(|a, b| a.access_key.cmp(&b.access_key));
        Ok(users)
    }

    pub(super) async fn user_get(&self, name: &str) -> BackendResult<UserEntry> {
        let info = app().iam.iam_sys.GetUserInfo(&self.ctx, name).await.map_err(|e| self.err(&e))?;
        Ok(user_entry(name, &info))
    }

    /// user_exists tells whether any credential with this access key is known.
    async fn user_exists(&self, name: &str) -> bool {
        name == root_access_key() || app().iam.iam_sys.GetUser(&self.ctx, name).await.1
    }

    pub(super) async fn user_add(&self, req: &NewUser) -> BackendResult<UserEntry> {
        if self.user_exists(&req.access_key).await {
            return Err(BackendError::new(409, format!("user {} already exists", req.access_key)));
        }
        let ureq = madmin::AddOrUpdateUserReq {
            SecretKey: req.secret_key.clone(),
            Status: madmin::AccountEnabled,
            ..Default::default()
        };
        app().iam.iam_sys.CreateUser(&self.ctx, &req.access_key, ureq).await.map_err(|e| self.err(&e))?;
        self.user_set_groups(&req.access_key, &req.groups).await?;
        if !req.policies.is_empty() {
            self.policies_set(&req.access_key, false, &req.policies).await?;
        }
        self.user_get(&req.access_key).await
    }

    pub(super) async fn user_set_status(&self, name: &str, enabled: bool) -> BackendResult<()> {
        let status = if enabled { madmin::AccountEnabled } else { madmin::AccountDisabled };
        app().iam.iam_sys.SetUserStatus(&self.ctx, name, status).await.map(|_| ()).map_err(|e| self.err(&e))
    }

    /// user_set_groups diffs the memberships of the user against the wanted groups.
    pub(super) async fn user_set_groups(&self, name: &str, groups: &[String]) -> BackendResult<()> {
        let have = if self.user_exists(name).await { self.groups_of(name).await } else { Vec::new() };
        for g in missing(groups, &have) {
            app().iam.iam_sys.GetGroupDescription(&g).await.map_err(|e| self.err(&e))?;
            app().iam.iam_sys.AddUsersToGroup(&self.ctx, &g, vec![name.to_string()]).await.map_err(|e| self.err(&e))?;
        }
        for g in missing(&have, groups) {
            let (_, res) = app().iam.iam_sys.RemoveUsersFromGroup(&self.ctx, &g, vec![name.to_string()]).await;
            res.map_err(|e| self.err(&e))?;
        }
        Ok(())
    }

    pub(super) async fn user_remove(&self, name: &str) -> BackendResult<()> {
        if name == root_access_key() {
            return Err(BackendError::new(403, "the root user cannot be removed"));
        }
        let (u, ok) = app().iam.iam_sys.GetUser(&self.ctx, name).await;
        if !ok || u.Credentials.IsTemp() || u.Credentials.IsServiceAccount() {
            return Err(BackendError::not_found("the specified user does not exist"));
        }
        app().iam.iam_sys.DeleteUser(&self.ctx, name, true).await.map_err(|e| self.err(&e))
    }

    pub(super) async fn user_set_secret(&self, name: &str, secret_key: &str) -> BackendResult<()> {
        if name == root_access_key() {
            return Err(BackendError::new(403, "the root credentials are set by the server configuration"));
        }
        app().iam.iam_sys.SetUserSecretKey(&self.ctx, name, secret_key).await.map_err(|e| self.err(&e))
    }

    pub(super) async fn user_policy_json(&self, name: &str) -> BackendResult<String> {
        policy_json(&self.combined_policy(name).await?)
    }
}
