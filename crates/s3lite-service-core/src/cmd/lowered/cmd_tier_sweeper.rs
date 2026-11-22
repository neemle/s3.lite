//! Items lowered out of `cmd/tier_sweeper` so that the crates form a DAG (services split, phase A).

use crate::cmd::TiersState;
use s3lite_ports::cmd::RemoteVersionID;
use anyhow::Result;
use s3lite_ctx::Ctx;
// "context"
// "internal/bucket/lifecycle"
use s3lite_bucket_rules::internal::bucket::lifecycle;

#[derive(Debug, Clone, Default)]
pub struct Jentry {
    pub bucket: String,
    pub object: String,
    pub remote_object: String,
    pub remote_version_id: String,
    pub tier_name: String,
}

pub async fn delete_object_from_remote_tier(tiers: &TiersState, ctx: &Ctx, obj_name: &str, rv_id: &str, tier_name: &str) -> Result<()> {
    let w = tiers.tier_config_mgr.get_driver(ctx, tier_name).await?;
    w.remove_entries(obj_name, RemoteVersionID(rv_id.to_string())).await
}
