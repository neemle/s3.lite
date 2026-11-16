//! PORT OF go-src/cmd/bucket-cors-handlers.go (203 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use base64::Engine as _;
use crate::domain::kernel::units;
use crate::madmin;
use crate::internal::bucket::cors;
use crate::internal::hash as hashpkg;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::vendor::mux;
use crate::vendor::net_http as http;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use crate::vendor::io;
use crate::vendor::errors;
use crate::pkg::policy;

// maxBucketCorsSize is the maximum allowed size of a CORS configuration document.
pub const maxBucketCorsSize: i64 = 64 * units::KIB;

impl objectAPIHandlers {
    // PutBucketCorsHandler - PUT bucket cors.
    pub async fn PutBucketCorsHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "PutBucketCors");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::PutBucketCorsAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        if r.ContentLength <= 0 {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrMissingContentLength), &r.URL);
            return;
        }
        if r.ContentLength > maxBucketCorsSize {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrEntityTooLarge), &r.URL);
            return;
        }

        // PutBucketCors requires a Content-Md5 or a supported full-header
        // checksum. validateLengthAndChecksum wraps r.Body so the supplied digest
        // is verified as the body is read below.
        if !validateLengthAndChecksum(r) {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrMissingContentMD5), &r.URL);
            return;
        }

        let corsBytes = match s3lite_rt::io::read_all(&mut r.Body).await.map_err(anyhow::Error::from) {
            Ok(b) => b,
            Err(err) => {
                if s3lite_errkit::has(&err, &hashpkg::ErrInvalidChecksum) {
                    writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrBadDigest), &r.URL);
                    return;
                }
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let corsCfg = match cors::ParseBucketCorsConfig(&mut std::io::Cursor::new(&corsBytes)) {
            Ok(c) => c,
            Err(err) => {
                writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrMalformedXML), &r.URL);
                return;
            }
        };
        if let Err(err) = corsCfg.Validate() {
            writeErrorResponse(&ctx, w, APIError {
                Code: "MalformedXML".to_string(),
                HTTPStatusCode: http::StatusCode::BAD_REQUEST,
                Description: err.to_string(),
                ..Default::default()
            }, &r.URL);
            return;
        }

        let updatedAt = match updateLocalBucketCORSMetadata(SrDeps::of(self.app), &objAPI, &bucket, Some(corsBytes.clone())).await {
            Ok(t) => t,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Call site replication hook.
        //
        // We encode the xml bytes as base64 to ensure there are no encoding
        // errors.
        let cfgStr = base64::engine::general_purpose::STANDARD.encode(&corsBytes);
        replLogIf(&ctx, self.app.repl.site_replication_sys.BucketMetaHook(madmin::SRBucketMeta {
            Type: madmin::SRBucketMetaTypeCorsConfig.to_string(),
            Bucket: bucket.clone(),
            Cors: Some(cfgStr),
            UpdatedAt: updatedAt,
            ..Default::default()
        }).await, &[]);

        writeSuccessResponseHeadersOnly(w);
    }

    // GetBucketCorsHandler - GET bucket cors.
    pub async fn GetBucketCorsHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketCors");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketCorsAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let (configData, _) = match self.app.buckets.bucket_metadata_sys.GetCorsConfigXML(&bucket).await {
            Ok(v) => v,
            Err(err) => {
                if s3lite_errkit::has(&err, &ConfigError::NotFound) {
                    writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrNoSuchCORSConfiguration), &r.URL);
                    return;
                }
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        writeSuccessResponseXML(w, configData);
    }

    // DeleteBucketCorsHandler - DELETE bucket cors.
    pub async fn DeleteBucketCorsHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "DeleteBucketCors");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::DeleteBucketCorsAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let updatedAt = match updateLocalBucketCORSMetadata(SrDeps::of(self.app), &objAPI, &bucket, None).await {
            Ok(t) => t,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        replLogIf(&ctx, self.app.repl.site_replication_sys.BucketMetaHook(madmin::SRBucketMeta {
            Type: madmin::SRBucketMetaTypeCorsConfig.to_string(),
            Bucket: bucket.clone(),
            Cors: None,
            UpdatedAt: updatedAt,
            ..Default::default()
        }).await, &[]);

        writeSuccessNoContent(w);
    }
}
