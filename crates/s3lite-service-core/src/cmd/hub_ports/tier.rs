//! Narrow ports of the remote tier configuration (DOS-114): what the request paths, the engines, the scanner, the metrics and the
//! admin API ask of the tier configuration manager without naming it. The manager (`TierConfigMgr`) lives in the tier crate, above
//! this one, and implements them; `TierManagerHandle` is the slot trait of the process state (`TiersState::tier_config_mgr`).
//!
//! Why seams (§302.1): the slot is read by crates below the tier crate (the object engines, the S3 API, the scanner) and the type
//! needs the process state above this crate, so the dependency is inverted across a layer boundary; every trait has >= 2 consumers.
#![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use crate::cmd::reload;
use crate::cmd::app_state::tiers;
use s3lite_bucket_types::bucket_meta_ports::BucketMetadataRegistry;
use s3lite_host_ports::hub_any::HubAny;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_xl_storage::cmd::remove_entries;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_ports::cmd::RemoteVersionID;
use s3lite_ports::ports::tier::WarmBackend;

/// What the request paths ask of the configured tiers: is any configured, what kind is one, which backend serves it.
/// Contract: every call answers from the configuration the manager holds now (no I/O except the backend construction of `get_driver`);
/// an unknown tier is `false`/`"internal"`/an `ERR_TIER_NOT_FOUND` admin error.
#[async_trait::async_trait]
pub trait TierLookup: Send + Sync {
    fn empty(&self) -> bool;
    fn tier_type(&self, name: &str) -> String;
    fn list_tiers(&self) -> Vec<admin_types::TierConfig>;
    fn is_tier_valid(&self, tier_name: &str) -> bool;
    async fn get_driver(&self, ctx: &Ctx, tier_name: &str) -> Result<Arc<dyn WarmBackend>>;
}

/// What the admin API changes in the tier configuration. Contract: a change is kept in memory only; `save` writes the whole
/// configuration to the config store and the caller tells the peers to reload.
#[async_trait::async_trait]
pub trait TierConfigEditing: Send + Sync {
    async fn add_entry(&self, ctx: &Ctx, tier: admin_types::TierConfig, ignore_in_use: bool) -> Result<()>;
    async fn edit(&self, ctx: &Ctx, tier_name: &str, creds: admin_types::TierCreds) -> Result<()>;
    async fn remove_entries(&self, ctx: &Ctx, tier: &str, force: bool) -> Result<()>;
    async fn verify(&self, ctx: &Ctx, tier: &str) -> Result<()>;
    async fn save(&self, ctx: &Ctx, obj_api: &dyn ObjectLayer) -> Result<()>;
}

/// How the configuration is read from the config store and when it was read last.
/// Contract: `reload` keeps the old configuration when the store cannot be read; `initialize` also starts the periodic refresh of a
/// distributed setup.
#[async_trait::async_trait]
pub trait TierConfigReloading: Send + Sync {
    async fn reload(&self, ctx: &Ctx, obj_api: &dyn ObjectLayer) -> Result<()>;
    fn refreshed_at(&self) -> Timestamp;
    async fn initialize(self: Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()>;
}

/// The slot trait of `TiersState::tier_config_mgr`.
pub trait TierManagerHandle: HubAny + TierLookup + TierConfigEditing + TierConfigReloading + Send + Sync {}
impl<T: HubAny + TierLookup + TierConfigEditing + TierConfigReloading + Send + Sync> TierManagerHandle for T {}

/// A remote object that the tier journal has to delete (the lifecycle workers queue them, the tier sweeper works them off).
#[derive(Debug, Clone, Default)]
pub struct Jentry {
    pub bucket: String,
    pub object: String,
    pub remote_object: String,
    pub remote_version_id: String,
    pub tier_name: String,
}

/// Removes the remote copy of a transitioned object from its tier.
pub async fn delete_object_from_remote_tier(tiers: &TiersState, ctx: &Ctx, obj_name: &str, rv_id: &str, tier_name: &str) -> Result<()> {
    let w = tiers.tier_config_mgr.get_driver(ctx, tier_name).await?;
    w.remove_entries(obj_name, RemoteVersionID(rv_id.to_string())).await
}
