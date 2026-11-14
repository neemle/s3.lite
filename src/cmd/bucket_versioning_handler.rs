//! PORT OF go-src/cmd/bucket-versioning-handler.go (162 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use base64::Engine as _;
use crate::internal::bucket::versioning;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::madmin;
use crate::pkg::policy;
use crate::vendor::humanize; // github.com/dustin/go-humanize
use crate::vendor::mux;
use crate::vendor::net_http::{Request, StatusBadRequest};
use crate::vendor::xml; // encoding/xml

pub const bucketVersioningConfig: &str = "versioning.xml";

// Maximum size of bucket versioning configuration payload sent to the PutBucketVersioningHandler.
pub const maxBucketVersioningConfigSize: i64 = 1 * humanize::MiByte;

impl objectAPIHandlers {
    // PutBucketVersioningHandler - PUT Bucket Versioning.
    // ----------
    pub async fn PutBucketVersioningHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "PutBucketVersioning");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objectAPI = self.ObjectAPI();
        if objectAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objectAPI = objectAPI.unwrap();

        let s3Error = checkRequestAuthType(&ctx, r, policy::PutBucketVersioningAction, &bucket, "").await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        let v = match versioning::ParseConfig(&mut std::io::Read::take(&mut r.Body, maxBucketVersioningConfigSize as u64)) {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        if globalSiteReplicationSys.isEnabled() && !v.Enabled() {
            writeErrorResponse(&ctx, w, APIError {
                Code: "InvalidBucketState".to_string(),
                Description: "Cluster replication is enabled on this site, versioning cannot be suspended on bucket.".to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            }, &r.URL);
            return;
        }

        let rcfg = globalBucketObjectLockSys.Get(&bucket).await.unwrap_or_default();
        if rcfg.LockEnabled && (v.Suspended() || v.PrefixesExcluded()) {
            writeErrorResponse(&ctx, w, APIError {
                Code: "InvalidBucketState".to_string(),
                Description: "An Object Lock configuration is present on this bucket, versioning cannot be suspended.".to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            }, &r.URL);
            return;
        }
        // rc, _ := getReplicationConfig(ctx, bucket); rc != nil
        if let Ok(Some(rc)) = getReplicationConfig(&ctx, &bucket).await {
            if v.Suspended() {
                writeErrorResponse(&ctx, w, APIError {
                    Code: "InvalidBucketState".to_string(),
                    Description: "A replication configuration is present on this bucket, bucket wide versioning cannot be suspended.".to_string(),
                    HTTPStatusCode: StatusBadRequest,
                    ..Default::default()
                }, &r.URL);
                return;
            }
        }

        let configData = match xml::Marshal(&v) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let (result, err) = globalBucketMetadataSys.updateAndParseMetadata(&ctx, &bucket, bucketVersioningConfig, configData, false, false, None).await;
        if let Some(err) = err {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Call site replication hook.
        //
        // We encode the xml bytes as base64 to ensure there are no encoding
        // errors.
        let cfgStr = base64::engine::general_purpose::STANDARD.encode(&result.meta.VersioningConfigXML);
        let hookRes = globalSiteReplicationSys.BucketMetaHook(madmin::SRBucketMeta {
            Type: madmin::SRBucketMetaTypeVersionConfig.to_string(),
            Bucket: bucket.clone(),
            Versioning: Some(cfgStr),
            UpdatedAt: result.updatedAt,
            ..Default::default()
        }).await;
        replLogIf(&ctx, hookRes.as_ref().err(), &[]);

        writeSuccessResponseHeadersOnly(w);
    }

    // GetBucketVersioningHandler - GET Bucket Versioning.
    // ----------
    pub async fn GetBucketVersioningHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketVersioning");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objectAPI = self.ObjectAPI();
        if objectAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objectAPI = objectAPI.unwrap();

        let s3Error = checkRequestAuthType(&ctx, r, policy::GetBucketVersioningAction, &bucket, "").await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists.
        if let Err(err) = objectAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let config = match globalBucketVersioningSys.Get(&bucket).await {
            Ok(c) => c,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let configData = match xml::Marshal(&config) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Write bucket versioning configuration to client
        writeSuccessResponseXML(w, configData);
    }
}
