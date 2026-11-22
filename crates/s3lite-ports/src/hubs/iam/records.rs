//! Identity and policy records as the store keeps them.
#![warn(unused_must_use)]
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::{PolicyDoc, UserIdentity};
use std::collections::HashMap;

/// Identity and policy records as the store keeps them (site replication snapshots them).
#[async_trait::async_trait]
pub trait IamRecordSnapshots: Send + Sync {
    async fn get_service_account_identity(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)>;
    async fn get_temp_account(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)>;
    async fn list_policy_docs(&self, ctx: &Ctx, bucket_name: &str) -> Result<HashMap<String, PolicyDoc>>;
}
