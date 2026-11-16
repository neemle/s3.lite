//! IamBackend implemented over the server's IAM system (`globalIAMSys`). Like the object-layer adapter it
//! lives with the console shims; the console adapter itself (`s3lite_console::console`) never touches a cmd global.
use s3lite_ctx::Ctx;
use s3lite_api::cmd::{toAdminAPIErr, IamState};
use s3lite_console::console::backend::{BackendError, BackendResult};
use s3lite_console::console::iam_port::*;
use s3lite_api::vendor::*;
use async_trait::async_trait;

/// IamSysBackend drives the IAM system of one server for one console.
pub struct IamSysBackend {
    pub(super) ctx: Ctx,
    pub(super) iam: &'static IamState,
}

/// constant_time_eq compares secrets without an early exit.
pub(super) fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

impl IamSysBackend {
    pub fn new(iam: &'static IamState, ctx: Ctx) -> IamSysBackend {
        IamSysBackend { ctx, iam }
    }

    /// root_key is the access key of the root credentials.
    pub(super) fn root_key(&self) -> String {
        self.iam.active_cred.read().AccessKey.clone()
    }

    /// err maps an IAM error to the HTTP status and message of the admin API.
    pub(super) fn err(&self, e: &anyhow::Error) -> BackendError {
        let api = toAdminAPIErr(&self.ctx, e);
        BackendError {
            status: api.HTTPStatusCode.clamp(400, 599) as u16,
            message: api.Description.clone(),
            detail: format!("{}: {}", api.Code, api.Description),
        }
    }
}

#[async_trait]
impl IamBackend for IamSysBackend {
    fn root_access_key(&self) -> String {
        self.root_key()
    }

    async fn login(&self, access_key: &str, secret_key: &str) -> BackendResult<Identity> {
        self.user_login(access_key, secret_key).await
    }

    async fn allowed(&self, who: &Identity, access: &Access<'_>) -> bool {
        self.is_allowed(who, access).await
    }

    async fn permissions(&self, who: &Identity) -> BackendResult<Permissions> {
        self.session_permissions(who).await
    }

    async fn effective_policy(&self, who: &Identity) -> BackendResult<String> {
        self.identity_policy(who).await
    }

    async fn list_users(&self) -> BackendResult<Vec<UserEntry>> {
        self.users_list().await
    }

    async fn get_user(&self, name: &str) -> BackendResult<UserEntry> {
        self.user_get(name).await
    }

    async fn add_user(&self, req: &NewUser) -> BackendResult<UserEntry> {
        self.user_add(req).await
    }

    async fn set_user_status(&self, name: &str, enabled: bool) -> BackendResult<()> {
        self.user_set_status(name, enabled).await
    }

    async fn set_user_groups(&self, name: &str, groups: &[String]) -> BackendResult<()> {
        self.user_set_groups(name, groups).await
    }

    async fn remove_user(&self, name: &str) -> BackendResult<()> {
        self.user_remove(name).await
    }

    async fn set_user_secret(&self, name: &str, secret_key: &str) -> BackendResult<()> {
        self.user_set_secret(name, secret_key).await
    }

    async fn user_policy(&self, name: &str) -> BackendResult<String> {
        self.user_policy_json(name).await
    }

    async fn list_groups(&self) -> BackendResult<Vec<String>> {
        self.groups_list().await
    }

    async fn get_group(&self, name: &str) -> BackendResult<GroupEntry> {
        self.group_get(name).await
    }

    async fn add_group(&self, name: &str, members: &[String]) -> BackendResult<()> {
        self.group_add(name, members).await
    }

    async fn set_group_members(&self, name: &str, members: &[String]) -> BackendResult<()> {
        self.group_set_members(name, members).await
    }

    async fn set_group_status(&self, name: &str, enabled: bool) -> BackendResult<()> {
        self.group_set_status(name, enabled).await
    }

    async fn remove_group(&self, name: &str) -> BackendResult<()> {
        self.group_remove(name).await
    }

    async fn list_policies(&self) -> BackendResult<Vec<PolicyEntry>> {
        self.policies_list().await
    }

    async fn get_policy(&self, name: &str) -> BackendResult<PolicyEntry> {
        self.policy_get(name)
    }

    async fn add_policy(&self, name: &str, document: &str) -> BackendResult<PolicyEntry> {
        self.policy_add(name, document).await
    }

    async fn remove_policy(&self, name: &str) -> BackendResult<()> {
        self.policy_remove(name).await
    }

    async fn policy_users(&self, name: &str) -> BackendResult<Vec<String>> {
        Ok(self.policy_entities(name).await?.0)
    }

    async fn policy_groups(&self, name: &str) -> BackendResult<Vec<String>> {
        Ok(self.policy_entities(name).await?.1)
    }

    async fn set_policies(&self, entity: &str, is_group: bool, policies: &[String]) -> BackendResult<()> {
        self.policies_set(entity, is_group, policies).await
    }

    async fn list_service_accounts(&self, parent: &str) -> BackendResult<Vec<SvcAccountEntry>> {
        self.svc_list(parent).await
    }

    async fn get_service_account(&self, access_key: &str) -> BackendResult<SvcAccountEntry> {
        self.svc_get(access_key).await
    }

    async fn create_service_account(&self, req: &NewSvcAccount) -> BackendResult<Creds> {
        self.svc_create(req).await
    }

    async fn update_service_account(&self, access_key: &str, req: &SvcAccountUpdate) -> BackendResult<()> {
        self.svc_update(access_key, req).await
    }

    async fn delete_service_account(&self, access_key: &str) -> BackendResult<()> {
        self.svc_delete(access_key).await
    }

    async fn service_account_parent(&self, access_key: &str) -> BackendResult<String> {
        self.svc_parent(access_key)
    }
}
