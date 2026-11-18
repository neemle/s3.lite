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
pub(crate) static errTierReservedName: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierReserved".to_string(),
    Message: "Cannot use reserved tier name".to_string(),
    StatusCode: 400,
});

impl adminAPIHandlers {
    // AddTierHandler - PUT /api/v1/tiers
    pub(crate) async fn AddTierHandler(&self, mut c: AdminCall) -> AdminResult {
        let (objAPI, _) = c.auth(policy::SetTierAction).await?;
        let reqBytes = c.body(maxEConfigJSONSize).await?;
        let cfg: admin_types::TierConfig = serde_json::from_slice(&reqBytes).map_err(|err| c.fail_err(&Error::from(err)))?;
        let ignoreInUse = c.form("force").parse::<bool>().unwrap_or(false); // strconv.ParseBool
        // Disallow remote tiers with internal storage class names
        if cfg.Name == storageclass::STANDARD || cfg.Name == storageclass::RRS {
            return Err(c.fail_err(&Error::new(errTierReservedName.clone())));
        }
        let tiers = &self.app.tiers.tier_config_mgr;
        // Refresh from the disk in case we had missed notifications about edits from peers.
        tiers.Reload(&c.ctx, &*objAPI).await.map_err(|err| c.fail_err(&err))?;
        tiers.Add(&c.ctx, cfg, ignoreInUse).await.map_err(|err| c.fail_err(&err))?;
        self.saveTiers(&c, &*objAPI).await?;
        c.ok()
    }

    // ListTierHandler - GET /api/v1/tiers
    pub(crate) async fn ListTierHandler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::ListTierAction).await?;
        let tierMgr = &self.app.tiers.tier_config_mgr;
        let mut resp = c.ok_json(&tierMgr.ListTiers())?;
        set_header(&mut resp, tierCfgRefreshAtHdr, &tierMgr.refreshedAt().to_string());
        Ok(resp)
    }

    // EditTierHandler - POST /api/v1/tiers/{tier}
    pub(crate) async fn EditTierHandler(&self, mut c: AdminCall) -> AdminResult {
        let (objAPI, _) = c.auth(policy::SetTierAction).await?;
        let scName = c.var("tier");
        let reqBytes = c.body(maxEConfigJSONSize).await?;
        let creds: admin_types::TierCreds = serde_json::from_slice(&reqBytes).map_err(|err| c.fail_err(&Error::from(err)))?;
        let tiers = &self.app.tiers.tier_config_mgr;
        // Refresh from the disk in case we had missed notifications about edits from peers.
        tiers.Reload(&c.ctx, &*objAPI).await.map_err(|err| c.fail_err(&err))?;
        tiers.Edit(&c.ctx, &scName, creds).await.map_err(|err| c.fail_err(&err))?;
        self.saveTiers(&c, &*objAPI).await?;
        c.ok()
    }

    // RemoveTierHandler - DELETE /api/v1/tiers/{tier}?force=true
    pub(crate) async fn RemoveTierHandler(&self, c: AdminCall) -> AdminResult {
        let (objAPI, _) = c.auth(policy::SetTierAction).await?;
        let tiers = &self.app.tiers.tier_config_mgr;
        tiers.Reload(&c.ctx, &*objAPI).await.map_err(|err| c.fail_err(&err))?;
        tiers.Remove(&c.ctx, &c.var("tier"), c.form("force") == "true").await.map_err(|err| c.fail_err(&err))?;
        self.saveTiers(&c, &*objAPI).await?;
        c.ok()
    }

    // VerifyTierHandler - GET /api/v1/tiers/{tier}/verify
    pub(crate) async fn VerifyTierHandler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::ListTierAction).await?;
        self.app.tiers.tier_config_mgr.Verify(&c.ctx, &c.var("tier")).await.map_err(|err| c.fail_err(&err))?;
        c.ok()
    }

    // TierStatsHandler - GET /api/v1/tier-stats
    pub(crate) async fn TierStatsHandler(&self, c: AdminCall) -> AdminResult {
        let (objAPI, _) = c.auth(policy::ListTierAction).await?;
        let dui = loadDataUsageFromBackend(&c.ctx.to_token(), objAPI.clone()).await.map_err(|err| c.fail_err(&err))?;
        let tierStats = dui.tierStats(&self.app.tiers);
        let dailyStats = self.app.notify.notification_sys.GetLastDayTierStats(&c.ctx).await;
        c.ok_json(&dailyStats.addToTierInfo(tierStats))
    }

    /// Saves the tier configuration and tells the peers to load it.
    async fn saveTiers(&self, c: &AdminCall, objAPI: &dyn ObjectLayer) -> std::result::Result<(), rest_kit::AdminErr> {
        self.app.tiers.tier_config_mgr.Save(&c.ctx, objAPI).await.map_err(|err| c.fail_err(&err))?;
        self.app.notify.notification_sys.LoadTransitionTierConfig(&c.ctx).await;
        Ok(())
    }
}
