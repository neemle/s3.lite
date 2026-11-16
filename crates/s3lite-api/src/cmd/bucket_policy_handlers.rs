//! PORT OF go-src/cmd/bucket-policy-handlers.go (209 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::io;
use crate::domain::kernel::units;
use crate::vendor::mux;
use crate::vendor::net_http as http;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use crate::internal::http as xhttp;
use crate::madmin;
use crate::internal::logger;
use crate::pkg::policy;

// As per AWS S3 specification, 20KiB policy JSON data is allowed.
pub const maxBucketPolicySize: i64 = 20 * units::KIB;


impl objectAPIHandlers {
    // PutBucketPolicyHandler - This HTTP handler stores given bucket policy configuration as per
    // https://docs.aws.amazon.com/AmazonS3/latest/dev/access-policy-language-overview.html
    pub async fn PutBucketPolicyHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "PutBucketPolicy");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::PutBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists.
        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Error out if Content-Length is missing.
        // PutBucketPolicy always needs Content-Length.
        if r.ContentLength <= 0 {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrMissingContentLength), &r.URL);
            return;
        }

        // Error out if Content-Length is beyond allowed size.
        if r.ContentLength > maxBucketPolicySize {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrPolicyTooLarge), &r.URL);
            return;
        }

        let bucketPolicyBytes = match s3lite_rt::io::read_all(&mut tokio::io::AsyncReadExt::take(&mut r.Body, r.ContentLength.max(0) as u64)).await.map_err(anyhow::Error::from) {
            Ok(b) => b,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let bucketPolicy = match parseBucketPolicyStrictBytes(&bucketPolicyBytes, &bucket) {
            Ok(p) => p,
            Err(err) => {
                writeErrorResponse(&ctx, w, APIError {
                    Code: "MalformedPolicy".to_string(),
                    HTTPStatusCode: http::StatusCode::BAD_REQUEST,
                    Description: err.to_string(),
                    ..Default::default()
                }, &r.URL);
                return;
            }
        };

        // Version in policy must not be empty
        if bucketPolicy.Version == "" {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrPolicyInvalidVersion), &r.URL);
            return;
        }

        let configData = match canonicalBucketPolicy(&bucketPolicy) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let (result, err) = self.app.buckets.bucket_metadata_sys.updateAndParseMetadata(&ctx, &bucket, bucketPolicyConfig, configData.unwrap_or_default(), false, false, None).await;
        if let Some(err) = err {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Call site replication hook.
        replLogIf(&ctx, self.app.repl.site_replication_sys.BucketMetaHook(madmin::SRBucketMeta {
            Type: madmin::SRBucketMetaTypePolicy.to_string(),
            Bucket: bucket.clone(),
            Policy: result.meta.PolicyConfigJSON.clone(),
            UpdatedAt: result.updatedAt,
            ..Default::default()
        }).await, &[]);

        // Success.
        writeSuccessNoContent(w);
    }

    // DeleteBucketPolicyHandler - This HTTP handler removes bucket policy configuration.
    pub async fn DeleteBucketPolicyHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "DeleteBucketPolicy");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::DeleteBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists.
        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let updatedAt = match self.app.buckets.bucket_metadata_sys.Delete(&ctx, &bucket, bucketPolicyConfig).await {
            Ok(t) => t,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Call site replication hook.
        replLogIf(&ctx, self.app.repl.site_replication_sys.BucketMetaHook(madmin::SRBucketMeta {
            Type: madmin::SRBucketMetaTypePolicy.to_string(),
            Bucket: bucket.clone(),
            UpdatedAt: updatedAt,
            ..Default::default()
        }).await, &[]);

        // Success.
        writeSuccessNoContent(w);
    }

    // GetBucketPolicyHandler - This HTTP handler returns bucket policy configuration.
    pub async fn GetBucketPolicyHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketPolicy");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists.
        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Read bucket access policy.
        let config = match self.app.buckets.policy_sys.Get(&bucket).await {
            Ok(c) => c,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let configData = match canonicalBucketPolicy(&config) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Write to client.
        writeSuccessResponseJSON(w, configData.unwrap_or_default());
    }
}
