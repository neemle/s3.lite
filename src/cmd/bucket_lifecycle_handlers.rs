//! PORT OF go-src/cmd/bucket-lifecycle-handlers.go (230 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::xml; // encoding/xml
use crate::vendor::net_http as http;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use crate::vendor::strconv;
use crate::vendor::time;
use crate::internal::bucket::lifecycle;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::vendor::mux;
use crate::pkg::policy;

// Lifecycle configuration file.
pub const bucketLifecycleConfig: &str = "lifecycle.xml";

impl objectAPIHandlers {
    // PutBucketLifecycleHandler - This HTTP handler stores given bucket lifecycle configuration as per
    // https://docs.aws.amazon.com/AmazonS3/latest/dev/object-lifecycle-mgmt.html
    pub async fn PutBucketLifecycleHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "PutBucketLifecycle");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        // PutBucketLifecycle always needs a Content-Md5
        if !validateLengthAndChecksum(r) {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrMissingContentMD5), &r.URL);
            return;
        }

        let s3Error = checkRequestAuthType(&ctx, r, policy::PutBucketLifecycleAction, &bucket, "").await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists.
        let rcfg = match globalBucketObjectLockSys.Get(&bucket).await {
            Ok(rcfg) => rcfg,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let mut bucketLifecycle = match lifecycle::ParseLifecycleConfigWithID(&mut r.Body) {
            Ok(l) => l,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Validate the received bucket policy document
        if let Err(err) = bucketLifecycle.Validate(&rcfg) {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Validate the transition storage ARNs
        if let Err(err) = validateTransitionTier(&bucketLifecycle).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Create a map of updated set of rules in request
        let mut updatedRules: HashMap<String, lifecycle::Rule> = HashMap::with_capacity(bucketLifecycle.Rules.len());
        for rule in bucketLifecycle.Rules.iter() {
            updatedRules.insert(rule.ID.clone(), rule.clone());
        }

        // Get list of rules for the bucket from disk
        let meta = match globalBucketMetadataSys.GetConfigFromDisk(&ctx, &bucket).await {
            Ok(m) => m,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };
        let mut expiryRuleRemoved = false;
        if meta.LifecycleConfigXML.len() > 0 {
            let lcCfg = match lifecycle::Lifecycle::UnmarshalXMLBytes(&meta.LifecycleConfigXML) {
                Ok(c) => c,
                Err(err) => {
                    writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                    return;
                }
            };
            for rl in lcCfg.Rules.iter() {
                let updRule = updatedRules.get(&rl.ID);
                let ok = updRule.is_some();
                // original rule had expiry that is no longer in the new config,
                // or rule is present but missing expiration flags
                if (!rl.Expiration.IsNull() || !rl.NoncurrentVersionExpiration.IsNull()) &&
                    (!ok || (updRule.unwrap().Expiration.IsNull() && updRule.unwrap().NoncurrentVersionExpiration.IsNull())) {
                    expiryRuleRemoved = true;
                }
            }
        }

        if bucketLifecycle.HasExpiry() || expiryRuleRemoved {
            let currtime = time::Now();
            bucketLifecycle.ExpiryUpdatedAt = Some(currtime);
        }

        let configData = match bucketLifecycle.MarshalXMLBytes() {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        if let Err(err) = globalBucketMetadataSys.Update(&ctx, &bucket, bucketLifecycleConfig, configData).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Success.
        writeSuccessResponseHeadersOnly(w);
    }

    // GetBucketLifecycleHandler - This HTTP handler returns bucket policy configuration.
    pub async fn GetBucketLifecycleHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketLifecycle");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let mut withUpdatedAt: bool = false;
        let updatedAtStr = r.Form.Get("withUpdatedAt");
        if updatedAtStr != "" {
            match strconv::ParseBool(&updatedAtStr) {
                Ok(b) => { withUpdatedAt = b; }
                Err(err) => {
                    writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrInvalidLifecycleQueryParameter), &r.URL);
                    return;
                }
            }
        }

        let s3Error = checkRequestAuthType(&ctx, r, policy::GetBucketLifecycleAction, &bucket, "").await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists.
        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let (config, updatedAt) = match globalBucketMetadataSys.GetLifecycleConfig(&bucket).await {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };
        // explicitly set ExpiryUpdatedAt nil as its meant for internal consumption only
        let mut config = (*config).clone();
        config.ExpiryUpdatedAt = None;

        let configData = match config.MarshalXMLBytes() {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        if withUpdatedAt {
            w.Header().Set(xhttp::MinIOLifecycleCfgUpdatedAt, &updatedAt.Format(iso8601Format));
        }
        // Write lifecycle configuration to client.
        writeSuccessResponseXML(w, configData);
    }

    // DeleteBucketLifecycleHandler - This HTTP handler removes bucket lifecycle configuration.
    pub async fn DeleteBucketLifecycleHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "DeleteBucketLifecycle");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthType(&ctx, r, policy::PutBucketLifecycleAction, &bucket, "").await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists.
        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        if let Err(err) = globalBucketMetadataSys.Delete(&ctx, &bucket, bucketLifecycleConfig).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Success.
        writeSuccessNoContent(w);
    }
}
