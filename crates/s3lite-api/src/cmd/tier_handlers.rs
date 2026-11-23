//! PORT OF go-src/cmd/tier-handlers.go (264 lines)
#![warn(unused_must_use)]
use crate::cmd::rest_kit;
use crate::cmd::admin_router::AdminAPIHandlers;
use s3lite_config::internal::config;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AuthPorts, BucketMetadataBroadcast, BucketMetadataRegistry, BucketMetadataStore,
    ClusterUsageReports, DataUsageCacheIO, DataUsageInfoTiers, HealingTrackerPersist,
    PeerRESTClientRoot, SrDepsPorts, TIER_CFG_REFRESH_AT_HDR, TierConfigEditing,
    TierConfigReloading, TierLookup, load_data_usage_from_backend, tiers,
};
use s3lite_types::prelude::Error;
use s3lite_types::reloc::api_errors::MAX_E_CONFIG_JSON_SIZE;
use s3lite_types::reloc::usage::AdminError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use super::rest_kit::{AdminCall, AdminResult, set_header};
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use std::sync::LazyLock;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "encoding/json", "io", "net/http", "strconv"
// jsoniter "github.com/json-iterator/go"
// "madmin-go/v3"
// "internal/config/storageclass"
// "pkg/policy"
use crate::internal::config::storageclass;
use crate::admin_types;
use crate::pkg::policy;

// error returned when reserved internal names are used.
pub(crate) static ERR_TIER_RESERVED_NAME: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierReserved".to_string(),
    message: "Cannot use reserved tier name".to_string(),
    status_code: 400,
});

impl AdminAPIHandlers {
    // AddTierHandler - PUT /api/v1/tiers
    pub(crate) async fn add_tier_handler(&self, mut call: AdminCall) -> AdminResult {
        let (obj_api, _) = call.auth(policy::SET_TIER_ACTION).await?;
        let req_bytes = call.body(MAX_E_CONFIG_JSON_SIZE).await?;
        let config: admin_types::TierConfig = serde_json::from_slice(&req_bytes).map_err(|err| call.fail_err(&Error::from(err)))?;
        let ignore_in_use = call.form("force").parse::<bool>().unwrap_or(false); // strconv.ParseBool
        // Disallow remote tiers with internal storage class names
        if config.name == storageclass::STANDARD || config.name == storageclass::RRS {
            return Err(call.fail_err(&Error::new(ERR_TIER_RESERVED_NAME.clone())));
        }
        let tiers = &self.app.tiers.tier_config_mgr;
        // Refresh from the disk in case we had missed notifications about edits from peers.
        tiers.reload(&call.ctx, &*obj_api).await.map_err(|err| call.fail_err(&err))?;
        tiers.add_entry(&call.ctx, config, ignore_in_use).await.map_err(|err| call.fail_err(&err))?;
        self.save_tiers(&call, &*obj_api).await?;
        call.ok()
    }

    // ListTierHandler - GET /api/v1/tiers
    pub(crate) async fn list_tier_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::LIST_TIER_ACTION).await?;
        let tier_mgr = &self.app.tiers.tier_config_mgr;
        call.ok_json(&tier_mgr.list_tiers()).map(|mut response| {
            set_header(&mut response, TIER_CFG_REFRESH_AT_HDR, &tier_mgr.refreshed_at().to_string());
            response
        })
    }

    // EditTierHandler - POST /api/v1/tiers/{tier}
    pub(crate) async fn edit_tier_handler(&self, mut call: AdminCall) -> AdminResult {
        let (obj_api, _) = call.auth(policy::SET_TIER_ACTION).await?;
        let sc_name = call.var("tier");
        let req_bytes = call.body(MAX_E_CONFIG_JSON_SIZE).await?;
        let creds: admin_types::TierCreds = serde_json::from_slice(&req_bytes).map_err(|err| call.fail_err(&Error::from(err)))?;
        let tiers = &self.app.tiers.tier_config_mgr;
        // Refresh from the disk in case we had missed notifications about edits from peers.
        tiers.reload(&call.ctx, &*obj_api).await.map_err(|err| call.fail_err(&err))?;
        tiers.edit(&call.ctx, &sc_name, creds).await.map_err(|err| call.fail_err(&err))?;
        self.save_tiers(&call, &*obj_api).await?;
        call.ok()
    }

    // RemoveTierHandler - DELETE /api/v1/tiers/{tier}?force=true
    pub(crate) async fn remove_tier_handler(&self, call: AdminCall) -> AdminResult {
        let (obj_api, _) = call.auth(policy::SET_TIER_ACTION).await?;
        let tiers = &self.app.tiers.tier_config_mgr;
        tiers.reload(&call.ctx, &*obj_api).await.map_err(|error| call.fail_err(&error))?;
        tiers.remove_entries(&call.ctx, &call.var("tier"), call.form("force") == "true").await.map_err(|error| call.fail_err(&error))?;
        self.save_tiers(&call, &*obj_api).await?;
        call.ok()
    }

    // VerifyTierHandler - GET /api/v1/tiers/{tier}/verify
    pub(crate) async fn verify_tier_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::LIST_TIER_ACTION).await?;
        self.app.tiers.tier_config_mgr.verify(&call.ctx, &call.var("tier")).await.map_err(|error| call.fail_err(&error))?;
        call.ok()
    }

    // TierStatsHandler - GET /api/v1/tier-stats
    pub(crate) async fn tier_stats_handler(&self, call: AdminCall) -> AdminResult {
        let (obj_api, _) = call.auth(policy::LIST_TIER_ACTION).await?;
        let dui = load_data_usage_from_backend(&call.ctx.to_token(), obj_api.clone()).await.map_err(|error| call.fail_err(&error))?;
        let tier_stats = dui.tier_stats(&self.app.tiers);
        let daily_stats = self.app.notify.notification_sys.get_last_day_tier_stats(&call.ctx).await;
        call.ok_json(&daily_stats.add_to_tier_info(tier_stats))
    }

    /// Saves the tier configuration and tells the peers to load it.
    async fn save_tiers(&self, call: &AdminCall, obj_api: &dyn ObjectLayer) -> std::result::Result<(), rest_kit::AdminErr> {
        self.app.tiers.tier_config_mgr.save(&call.ctx, obj_api).await.map_err(|error| call.fail_err(&error))?;
        self.app.notify.notification_sys.load_transition_tier_config(&call.ctx).await;
        Ok(())
    }
}
