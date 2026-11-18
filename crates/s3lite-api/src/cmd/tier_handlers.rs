//! PORT OF go-src/cmd/tier-handlers.go (264 lines)
#![warn(unused_must_use)]
use super::*;
use super::rest_kit::{AdminCall, AdminResult, set_header};
use crate::prelude::*;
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
    pub(crate) async fn add_tier_handler(&self, mut c: AdminCall) -> AdminResult {
        let (obj_api, _) = c.auth(policy::SET_TIER_ACTION).await?;
        let req_bytes = c.body(MAX_E_CONFIG_JSON_SIZE).await?;
        let cfg: admin_types::TierConfig = serde_json::from_slice(&req_bytes).map_err(|err| c.fail_err(&Error::from(err)))?;
        let ignore_in_use = c.form("force").parse::<bool>().unwrap_or(false); // strconv.ParseBool
        // Disallow remote tiers with internal storage class names
        if cfg.name == storageclass::STANDARD || cfg.name == storageclass::RRS {
            return Err(c.fail_err(&Error::new(ERR_TIER_RESERVED_NAME.clone())));
        }
        let tiers = &self.app.tiers.tier_config_mgr;
        // Refresh from the disk in case we had missed notifications about edits from peers.
        tiers.reload(&c.ctx, &*obj_api).await.map_err(|err| c.fail_err(&err))?;
        tiers.add_entry(&c.ctx, cfg, ignore_in_use).await.map_err(|err| c.fail_err(&err))?;
        self.save_tiers(&c, &*obj_api).await?;
        c.ok()
    }

    // ListTierHandler - GET /api/v1/tiers
    pub(crate) async fn list_tier_handler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::LIST_TIER_ACTION).await?;
        let tier_mgr = &self.app.tiers.tier_config_mgr;
        let mut resp = c.ok_json(&tier_mgr.list_tiers())?;
        set_header(&mut resp, TIER_CFG_REFRESH_AT_HDR, &tier_mgr.refreshed_at().to_string());
        Ok(resp)
    }

    // EditTierHandler - POST /api/v1/tiers/{tier}
    pub(crate) async fn edit_tier_handler(&self, mut c: AdminCall) -> AdminResult {
        let (obj_api, _) = c.auth(policy::SET_TIER_ACTION).await?;
        let sc_name = c.var("tier");
        let req_bytes = c.body(MAX_E_CONFIG_JSON_SIZE).await?;
        let creds: admin_types::TierCreds = serde_json::from_slice(&req_bytes).map_err(|err| c.fail_err(&Error::from(err)))?;
        let tiers = &self.app.tiers.tier_config_mgr;
        // Refresh from the disk in case we had missed notifications about edits from peers.
        tiers.reload(&c.ctx, &*obj_api).await.map_err(|err| c.fail_err(&err))?;
        tiers.edit(&c.ctx, &sc_name, creds).await.map_err(|err| c.fail_err(&err))?;
        self.save_tiers(&c, &*obj_api).await?;
        c.ok()
    }

    // RemoveTierHandler - DELETE /api/v1/tiers/{tier}?force=true
    pub(crate) async fn remove_tier_handler(&self, c: AdminCall) -> AdminResult {
        let (obj_api, _) = c.auth(policy::SET_TIER_ACTION).await?;
        let tiers = &self.app.tiers.tier_config_mgr;
        tiers.reload(&c.ctx, &*obj_api).await.map_err(|err| c.fail_err(&err))?;
        tiers.remove_entries(&c.ctx, &c.var("tier"), c.form("force") == "true").await.map_err(|err| c.fail_err(&err))?;
        self.save_tiers(&c, &*obj_api).await?;
        c.ok()
    }

    // VerifyTierHandler - GET /api/v1/tiers/{tier}/verify
    pub(crate) async fn verify_tier_handler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::LIST_TIER_ACTION).await?;
        self.app.tiers.tier_config_mgr.verify(&c.ctx, &c.var("tier")).await.map_err(|err| c.fail_err(&err))?;
        c.ok()
    }

    // TierStatsHandler - GET /api/v1/tier-stats
    pub(crate) async fn tier_stats_handler(&self, c: AdminCall) -> AdminResult {
        let (obj_api, _) = c.auth(policy::LIST_TIER_ACTION).await?;
        let dui = load_data_usage_from_backend(&c.ctx.to_token(), obj_api.clone()).await.map_err(|err| c.fail_err(&err))?;
        let tier_stats = dui.tier_stats(&self.app.tiers);
        let daily_stats = self.app.notify.notification_sys.get_last_day_tier_stats(&c.ctx).await;
        c.ok_json(&daily_stats.add_to_tier_info(tier_stats))
    }

    /// Saves the tier configuration and tells the peers to load it.
    async fn save_tiers(&self, c: &AdminCall, obj_api: &dyn ObjectLayer) -> std::result::Result<(), rest_kit::AdminErr> {
        self.app.tiers.tier_config_mgr.save(&c.ctx, obj_api).await.map_err(|err| c.fail_err(&err))?;
        self.app.notify.notification_sys.load_transition_tier_config(&c.ctx).await;
        Ok(())
    }
}
