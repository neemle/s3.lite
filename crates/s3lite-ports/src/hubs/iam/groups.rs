//! Administration of groups.
#![warn(unused_must_use)]
use anyhow::Result;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

#[async_trait::async_trait]
pub trait GroupAdministration: Send + Sync {
    async fn add_users_to_group(&self, ctx: &Ctx, group: &str, members: Vec<String>) -> Result<Timestamp>;
    async fn remove_users_from_group(&self, ctx: &Ctx, group: &str, members: Vec<String>) -> (Timestamp, Result<()>);
    async fn set_group_status(&self, ctx: &Ctx, group: &str, enabled: bool) -> Result<Timestamp>;
    async fn get_group_description(&self, group: &str) -> Result<admin_types::GroupDesc>;
    async fn list_groups(&self, ctx: &Ctx) -> Result<Vec<String>>;
}
