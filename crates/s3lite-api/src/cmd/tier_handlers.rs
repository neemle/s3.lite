//! PORT OF go-src/cmd/tier-handlers.go (264 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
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
// "mux"
// "pkg/policy"
use crate::internal::config::storageclass;
use crate::internal::http as xhttp;
use crate::madmin;
use crate::pkg::policy;
use crate::vendor::io as io_;
use crate::vendor::mux;
use crate::vendor::net_http::Request;

// error returned when reserved internal names are used.
pub static errTierReservedName: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierReserved".to_string(),
    Message: "Cannot use reserved tier name".to_string(),
    StatusCode: 400,
});

impl adminAPIHandlers {
    pub async fn AddTierHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = r.Context();

        let (objAPI, cred) = validateAdminReq(&ctx, w, r, policy::SetTierAction).await;
        if objAPI.is_none() {
            return;
        }
        let objAPI = objAPI.unwrap();

        let password = cred.SecretKey.clone();
        let reqBytes = match madmin::DecryptData(&password, std::io::Read::take(&mut r.Body, r.ContentLength.max(0) as u64)) {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErrWithErr(ErrAdminConfigBadJSON, Some(&err)), &r.URL);
                return;
            }
        };

        let cfg: madmin::TierConfig = match serde_json::from_slice(&reqBytes) {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, Error::from(err)), &r.URL);
                return;
            }
        };

        let mut ignoreInUse = false;
        let forceStr = r.Form.Get("force");
        if forceStr != "" {
            ignoreInUse = forceStr.parse::<bool>().unwrap_or(false); // strconv.ParseBool
        }

        // Disallow remote tiers with internal storage class names
        if cfg.Name == storageclass::STANDARD || cfg.Name == storageclass::RRS {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, Error::new(errTierReservedName.clone())), &r.URL);
            return;
        }

        // Refresh from the disk in case we had missed notifications about edits from peers.
        if let Err(err) = app().tiers.tier_config_mgr.Reload(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = app().tiers.tier_config_mgr.Add(&ctx, cfg, ignoreInUse).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = app().tiers.tier_config_mgr.Save(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }
        app().notify.notification_sys.LoadTransitionTierConfig(&ctx).await;

        writeSuccessNoContent(w);
    }

    pub async fn ListTierHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = r.Context();

        let (objAPI, _) = validateAdminReq(&ctx, w, r, policy::ListTierAction).await;
        if objAPI.is_none() {
            return;
        }
        let objAPI = objAPI.unwrap();

        let tiers = app().tiers.tier_config_mgr.ListTiers();
        // Go: a nil slice (no tiers configured) marshals as `null`
        let data = match if tiers.is_empty() { Ok(b"null".to_vec()) } else { serde_json::to_vec(&tiers) } {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, Error::from(err)), &r.URL);
                return;
            }
        };

        w.Header().Set(tierCfgRefreshAtHdr, &app().tiers.tier_config_mgr.refreshedAt().to_string());
        writeSuccessResponseJSON(w, &data);
    }

    pub async fn EditTierHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = r.Context();

        let (objAPI, cred) = validateAdminReq(&ctx, w, r, policy::SetTierAction).await;
        if objAPI.is_none() {
            return;
        }
        let objAPI = objAPI.unwrap();
        let vars = mux::Vars(r);
        let scName = vars.get("tier").cloned().unwrap_or_default();

        let password = cred.SecretKey.clone();
        let reqBytes = match madmin::DecryptData(&password, std::io::Read::take(&mut r.Body, r.ContentLength.max(0) as u64)) {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErrWithErr(ErrAdminConfigBadJSON, Some(&err)), &r.URL);
                return;
            }
        };

        let creds: madmin::TierCreds = match serde_json::from_slice(&reqBytes) {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, Error::from(err)), &r.URL);
                return;
            }
        };

        // Refresh from the disk in case we had missed notifications about edits from peers.
        if let Err(err) = app().tiers.tier_config_mgr.Reload(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = app().tiers.tier_config_mgr.Edit(&ctx, &scName, creds).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = app().tiers.tier_config_mgr.Save(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }
        app().notify.notification_sys.LoadTransitionTierConfig(&ctx).await;

        writeSuccessNoContent(w);
    }

    pub async fn RemoveTierHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = r.Context();

        let (objAPI, _) = validateAdminReq(&ctx, w, r, policy::SetTierAction).await;
        if objAPI.is_none() {
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let tier = vars.get("tier").cloned().unwrap_or_default();
        let force = r.Form.Get("force") == "true";

        if let Err(err) = app().tiers.tier_config_mgr.Reload(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = app().tiers.tier_config_mgr.Remove(&ctx, &tier, force).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = app().tiers.tier_config_mgr.Save(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }
        app().notify.notification_sys.LoadTransitionTierConfig(&ctx).await;

        writeSuccessNoContent(w);
    }

    pub async fn VerifyTierHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = r.Context();

        let (objAPI, _) = validateAdminReq(&ctx, w, r, policy::ListTierAction).await;
        if objAPI.is_none() {
            return;
        }

        let vars = mux::Vars(r);
        let tier = vars.get("tier").cloned().unwrap_or_default();
        if let Err(err) = app().tiers.tier_config_mgr.Verify(&ctx, &tier).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        writeSuccessNoContent(w);
    }

    pub async fn TierStatsHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = r.Context();

        let (objAPI, _) = validateAdminReq(&ctx, w, r, policy::ListTierAction).await;
        if objAPI.is_none() {
            return;
        }
        let objAPI = objAPI.unwrap();

        let dui = match loadDataUsageFromBackend(&ctx.to_token(), objAPI.clone()).await {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
                return;
            }
        };

        let mut tierStats = dui.tierStats();
        let dailyStats = app().notify.notification_sys.GetLastDayTierStats(&ctx).await;
        tierStats = dailyStats.addToTierInfo(tierStats);

        // Go: a nil slice (no tier stats) marshals as `null`
        let data = match if tierStats.is_empty() { Ok(b"null".to_vec()) } else { serde_json::to_vec(&tierStats) } {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, Error::from(err)), &r.URL);
                return;
            }
        };
        writeSuccessResponseJSON(w, &data);
    }
}
