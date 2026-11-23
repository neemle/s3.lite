//! A node with an in-memory S3 behind a loopback listener as the remote tier.
use crate::memory_s3::MemoryS3;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, TierConfig, TierS3, TierSrv};
use anyhow::anyhow;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::hub_ports::TierConfigEditing;
use s3lite_tier::{TierConfigMgr, TierSlot};
use s3lite_types::reloc::usage::AdminError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_testkit::services_server::TestServer;

pub const TIER_BUCKET: &str = "cold";

pub struct TierBed {
    pub server: TestServer,
    pub remote: MemoryS3,
}

impl TierBed {
    pub async fn start(tag: &str) -> TierBed {
        let server = TestServer::start(tag).await;
        let remote = MemoryS3::start().await;
        remote.make_bucket(TIER_BUCKET, true);
        TierBed { server, remote }
    }

    pub fn manager(&self) -> std::sync::Arc<TierConfigMgr> {
        self.server.app.tiers.tier_config_mgr.concrete_manager()
    }

    pub fn ctx(&self) -> Ctx {
        Ctx::background()
    }

    /// An S3 tier of the remote under the prefix `tier`.
    pub fn s3_tier(&self, name: &str) -> TierConfig {
        TierConfig {
            version: admin_types::TIER_CONFIG_VER.to_string(),
            type_: admin_types::S3,
            name: name.to_string(),
            s3: Some(TierS3 {
                name: name.to_string(),
                endpoint: self.remote.endpoint(),
                access_key: "tier-access".to_string(),
                secret_key: "tier-secret".to_string(),
                bucket: TIER_BUCKET.to_string(),
                prefix: "tier".to_string(),
                region: "us-east-1".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// A server tier (the remote is another s3.lite) of the remote under the prefix `tier`.
    pub fn srv_tier(&self, name: &str) -> TierConfig {
        TierConfig {
            version: admin_types::TIER_CONFIG_VER.to_string(),
            type_: admin_types::SRV,
            name: name.to_string(),
            srv: Some(TierSrv {
                name: name.to_string(),
                endpoint: self.remote.endpoint(),
                access_key: "tier-access".to_string(),
                secret_key: "tier-secret".to_string(),
                bucket: TIER_BUCKET.to_string(),
                prefix: "tier".to_string(),
                region: "us-east-1".to_string(),
            }),
            ..Default::default()
        }
    }

    /// The S3 tier added to the manager (with the probe against the remote).
    pub async fn add_s3_tier(&self, name: &str) {
        self.manager().add_entry(&self.ctx(), self.s3_tier(name), false).await.expect("tier");
    }
}

/// The code of the admin error in the chain of an error (what the admin API answers with).
pub fn admin_code(error: &anyhow::Error) -> String {
    s3lite_errkit::find::<_, AdminError>(error).map(|admin| admin.code.clone()).unwrap_or_else(|| format!("not an admin error: {error:#}"))
}
