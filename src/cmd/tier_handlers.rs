//! PORT OF go-src/cmd/tier-handlers.go (264 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of MinIO Object Storage stack
// (GNU AGPLv3, see original source header)

// "encoding/json", "io", "net/http", "strconv"
// jsoniter "github.com/json-iterator/go"
// "github.com/minio/madmin-go/v3"
// "github.com/minio/minio/internal/config/storageclass"
// "github.com/minio/mux"
// "github.com/pgsty/silo-pkg/v3/policy"
use crate::internal::config::storageclass;
use crate::internal::http as xhttp;
use crate::madmin;
use crate::pkg::policy;
use crate::vendor::io as io_;
use crate::vendor::mux;
use crate::vendor::net_http::Request;

// error returned when remote tier already exists
pub static errTierAlreadyExists: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierAlreadyExists".to_string(),
    Message: "Specified remote tier already exists".to_string(),
    StatusCode: 409, // http.StatusConflict
});
// error returned when remote tier is not found
pub static errTierNotFound: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierNotFound".to_string(),
    Message: "Specified remote tier was not found".to_string(),
    StatusCode: 404, // http.StatusNotFound
});
// error returned when remote tier name is not in uppercase
pub static errTierNameNotUppercase: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierNameNotUpperCase".to_string(),
    Message: "Tier name must be in uppercase".to_string(),
    StatusCode: 400, // http.StatusBadRequest
});
// error returned when remote tier bucket is not found
pub static errTierBucketNotFound: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierBucketNotFound".to_string(),
    Message: "Remote tier bucket not found".to_string(),
    StatusCode: 400,
});
// error returned when remote tier credentials are invalid.
pub static errTierInvalidCredentials: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierInvalidCredentials".to_string(),
    Message: "Invalid remote tier credentials".to_string(),
    StatusCode: 400,
});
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
        let reqBytes = match madmin::DecryptData(&password, io_::LimitReader(&mut r.Body, r.ContentLength)) {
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
        if let Err(err) = globalTierConfigMgr.Reload(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = globalTierConfigMgr.Add(&ctx, cfg, ignoreInUse).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = globalTierConfigMgr.Save(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }
        globalNotificationSys.LoadTransitionTierConfig(&ctx).await;

        writeSuccessNoContent(w);
    }

    pub async fn ListTierHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = r.Context();

        let (objAPI, _) = validateAdminReq(&ctx, w, r, policy::ListTierAction).await;
        if objAPI.is_none() {
            return;
        }
        let objAPI = objAPI.unwrap();

        let tiers = globalTierConfigMgr.ListTiers();
        // Go: a nil slice (no tiers configured) marshals as `null`
        let data = match if tiers.is_empty() { Ok(b"null".to_vec()) } else { serde_json::to_vec(&tiers) } {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, Error::from(err)), &r.URL);
                return;
            }
        };

        w.Header().Set(tierCfgRefreshAtHdr, &globalTierConfigMgr.refreshedAt().to_string());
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
        let reqBytes = match madmin::DecryptData(&password, io_::LimitReader(&mut r.Body, r.ContentLength)) {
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
        if let Err(err) = globalTierConfigMgr.Reload(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = globalTierConfigMgr.Edit(&ctx, &scName, creds).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = globalTierConfigMgr.Save(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }
        globalNotificationSys.LoadTransitionTierConfig(&ctx).await;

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

        if let Err(err) = globalTierConfigMgr.Reload(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = globalTierConfigMgr.Remove(&ctx, &tier, force).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = globalTierConfigMgr.Save(&ctx, &*objAPI).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }
        globalNotificationSys.LoadTransitionTierConfig(&ctx).await;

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
        if let Err(err) = globalTierConfigMgr.Verify(&ctx, &tier).await {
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

        let dui = match loadDataUsageFromBackend(&ctx, objAPI.clone()).await {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
                return;
            }
        };

        let mut tierStats = dui.tierStats();
        let dailyStats = globalNotificationSys.GetLastDayTierStats(&ctx).await;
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
