//! What the peer notification handlers ask of the IAM system: reload one entry from the backend.
#![warn(unused_must_use)]
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::IAMUserType;

#[async_trait::async_trait]
pub trait IamPeerReload: Send + Sync {
    async fn load_policy(&self, ctx: &Ctx, policy_name: &str) -> Result<()>;
    async fn load_policy_mapping(&self, ctx: &Ctx, user_or_group: &str, user_type: IAMUserType, is_group: bool) -> Result<()>;
    async fn load_user_by_access_key(&self, ctx: &Ctx, access_key: &str, user_type: IAMUserType) -> Result<()>;
    async fn load_user_after_delete(&self, ctx: &Ctx, access_key: &str) -> Result<()>;
    async fn load_service_account(&self, ctx: &Ctx, access_key: &str) -> Result<()>;
}

#[async_trait::async_trait]
pub trait IamGroupReload: Send + Sync {
    async fn load_group(&self, ctx: &Ctx, group: &str) -> Result<()>;
}
