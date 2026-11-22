//! Administration of users, service accounts and temporary credentials.
#![warn(unused_must_use)]
use anyhow::Result;
use s3lite_admin_types as admin_types;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{NewServiceAccountOpts, UpdateServiceAccountOpts};
use std::collections::HashMap;

#[async_trait::async_trait]
pub trait UserAdministration: Send + Sync {
    async fn create_user(&self, ctx: &Ctx, access_key: &str, user_request: admin_types::AddOrUpdateUserReq) -> Result<Timestamp>;
    async fn delete_user(&self, ctx: &Ctx, access_key: &str, notify_peers: bool) -> Result<()>;
    async fn set_user_status(&self, ctx: &Ctx, access_key: &str, status: admin_types::AccountStatus) -> Result<Timestamp>;
    async fn get_user_info(&self, ctx: &Ctx, name: &str) -> Result<admin_types::UserInfo>;
    async fn list_users(&self, ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>>;
}

#[async_trait::async_trait]
pub trait ServiceAccountAdministration: Send + Sync {
    async fn new_service_account(&self, ctx: &Ctx, parent_user: &str, groups: Vec<String>, options: NewServiceAccountOpts) -> Result<(auth::Credentials, Timestamp)>;
    async fn update_service_account(&self, ctx: &Ctx, access_key: &str, options: UpdateServiceAccountOpts) -> Result<Timestamp>;
    async fn delete_service_account(&self, ctx: &Ctx, access_key: &str, notify_peers: bool) -> Result<()>;
    async fn get_service_account(&self, ctx: &Ctx, access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)>;
    async fn list_service_accounts(&self, ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>>;
}

#[async_trait::async_trait]
pub trait TemporaryCredentials: Send + Sync {
    async fn set_temp_user(&self, ctx: &Ctx, access_key: &str, cred: auth::Credentials, policy_name: &str) -> Result<Timestamp>;
    async fn get_temporary_account(&self, ctx: &Ctx, access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)>;
    async fn list_sts_accounts(&self, ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>>;
    async fn revoke_tokens(&self, ctx: &Ctx, access_key: &str, token_revoke_type: &str) -> Result<()>;
    async fn list_all_access_keys(&self, ctx: &Ctx) -> Result<Vec<auth::Credentials>>;
}
