//! PORT OF go-src/cmd/bucket-encryption-handlers.go (214 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use base64::Engine as _;
use s3lite_xmlio as xml; // encoding/xml
use crate::vendor::io;
use crate::vendor::errors;
use crate::kms_go::kes;
use crate::madmin;
use crate::internal::kms;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::vendor::mux;
use crate::vendor::net_http as http;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use crate::pkg::policy;


impl objectAPIHandlers {
    // PutBucketEncryptionHandler - Stores given bucket encryption configuration
    // https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutBucketEncryption.html
    pub async fn PutBucketEncryptionHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "PutBucketEncryption");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::PutBucketEncryptionAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists.
        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Parse bucket encryption xml
        let encConfig = match validateBucketSSEConfig(&mut std::io::Read::take(&mut r.Body, maxBucketSSEConfigSize as u64)) {
            Ok(c) => c,
            Err(err) => {
                let apiErr = APIError {
                    Code: "MalformedXML".to_string(),
                    Description: format!("{} ({})", errorCodes[&ErrMalformedXML].Description, err),
                    HTTPStatusCode: errorCodes[&ErrMalformedXML].HTTPStatusCode,
                    ..Default::default()
                };
                writeErrorResponse(&ctx, w, apiErr, &r.URL);
                return;
            }
        };

        // Return error if KMS is not initialized
        if self.app.cfg.kms.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrKMSNotConfigured), &r.URL);
            return;
        }
        let kmsKey = encConfig.KeyID();
        if kmsKey != "" {
            let kmsContext = kms::Context::from([("s3.lite admin API".to_string(), "ServerInfoHandler".to_string())]); // Context for a test key operation
            let res = self.app.cfg.kms.as_ref().unwrap().GenerateKey(&mut kms::GenerateKeyRequest { Name: kmsKey.clone(), AssociatedData: kmsContext, ..Default::default() }).await;
            if let Err(err) = res {
                if s3lite_errkit::has(&err, &kes::ErrKeyNotFound) {
                    writeErrorResponse(&ctx, w, toAPIError(&ctx, anyhow::Error::new(EncryptionError::KMSKeyNotFound)), &r.URL);
                    return;
                }
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        }

        let configData = match xml::marshal(&encConfig) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Store the bucket encryption configuration in the object layer
        let updatedAt = match self.app.buckets.bucket_metadata_sys.Update(&ctx, &bucket, bucketSSEConfig, configData.clone()).await {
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
        let cfgStr = base64::engine::general_purpose::STANDARD.encode(&configData);
        replLogIf(&ctx, self.app.repl.site_replication_sys.BucketMetaHook(madmin::SRBucketMeta {
            Type: madmin::SRBucketMetaTypeSSEConfig.to_string(),
            Bucket: bucket.clone(),
            SSEConfig: Some(cfgStr),
            UpdatedAt: updatedAt,
            ..Default::default()
        }).await, &[]);

        writeSuccessResponseHeadersOnly(w);
    }

    // GetBucketEncryptionHandler - Returns bucket policy configuration
    // https://docs.aws.amazon.com/AmazonS3/latest/API/API_GetBucketEncryption.html
    pub async fn GetBucketEncryptionHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketEncryption");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketEncryptionAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists
        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let (config, _) = match self.app.buckets.bucket_metadata_sys.GetSSEConfig(&bucket).await {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let configData = match xml::marshal(&config) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Write bucket encryption configuration to client
        writeSuccessResponseXML(w, configData);
    }

    // DeleteBucketEncryptionHandler - Removes bucket encryption configuration
    pub async fn DeleteBucketEncryptionHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "DeleteBucketEncryption");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::PutBucketEncryptionAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists
        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // Delete bucket encryption config from object layer
        let updatedAt = match self.app.buckets.bucket_metadata_sys.Delete(&ctx, &bucket, bucketSSEConfig).await {
            Ok(t) => t,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Call site replication hook.
        replLogIf(&ctx, self.app.repl.site_replication_sys.BucketMetaHook(madmin::SRBucketMeta {
            Type: madmin::SRBucketMetaTypeSSEConfig.to_string(),
            Bucket: bucket.clone(),
            SSEConfig: None,
            UpdatedAt: updatedAt,
            ..Default::default()
        }).await, &[]);

        writeSuccessNoContent(w);
    }
}
