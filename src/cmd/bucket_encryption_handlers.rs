//! PORT OF go-src/cmd/bucket-encryption-handlers.go (214 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use base64::Engine as _;
use crate::vendor::xml; // encoding/xml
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

// Bucket Encryption configuration file name.
pub const bucketSSEConfig: &str = "bucket-encryption.xml";

impl objectAPIHandlers {
    // PutBucketEncryptionHandler - Stores given bucket encryption configuration
    // https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutBucketEncryption.html
    pub async fn PutBucketEncryptionHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "PutBucketEncryption");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthType(&ctx, r, policy::PutBucketEncryptionAction, &bucket, "").await;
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
        let encConfig = match validateBucketSSEConfig(&mut io::LimitReader(&mut r.Body, maxBucketSSEConfigSize)) {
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
        if GlobalKMS.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrKMSNotConfigured), &r.URL);
            return;
        }
        let kmsKey = encConfig.KeyID();
        if kmsKey != "" {
            let kmsContext = kms::Context::from([("s3.lite admin API".to_string(), "ServerInfoHandler".to_string())]); // Context for a test key operation
            let res = GlobalKMS.as_ref().unwrap().GenerateKey(&mut kms::GenerateKeyRequest { Name: kmsKey.clone(), AssociatedData: kmsContext, ..Default::default() }).await;
            if let Err(err) = res {
                if errors::Is(&err, &kes::ErrKeyNotFound) {
                    writeErrorResponse(&ctx, w, toAPIError(&ctx, OwnedErr(&EncryptionError::KMSKeyNotFound)), &r.URL);
                    return;
                }
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        }

        let configData = match xml::Marshal(&encConfig) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Store the bucket encryption configuration in the object layer
        let updatedAt = match globalBucketMetadataSys.Update(&ctx, &bucket, bucketSSEConfig, configData.clone()).await {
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
        replLogIf(&ctx, globalSiteReplicationSys.BucketMetaHook(madmin::SRBucketMeta {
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

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthType(&ctx, r, policy::GetBucketEncryptionAction, &bucket, "").await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Check if bucket exists
        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let (config, _) = match globalBucketMetadataSys.GetSSEConfig(&bucket).await {
            Ok(v) => v,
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

        // Write bucket encryption configuration to client
        writeSuccessResponseXML(w, configData);
    }

    // DeleteBucketEncryptionHandler - Removes bucket encryption configuration
    pub async fn DeleteBucketEncryptionHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "DeleteBucketEncryption");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthType(&ctx, r, policy::PutBucketEncryptionAction, &bucket, "").await;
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
        let updatedAt = match globalBucketMetadataSys.Delete(&ctx, &bucket, bucketSSEConfig).await {
            Ok(t) => t,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        // Call site replication hook.
        replLogIf(&ctx, globalSiteReplicationSys.BucketMetaHook(madmin::SRBucketMeta {
            Type: madmin::SRBucketMetaTypeSSEConfig.to_string(),
            Bucket: bucket.clone(),
            SSEConfig: None,
            UpdatedAt: updatedAt,
            ..Default::default()
        }).await, &[]);

        writeSuccessNoContent(w);
    }
}
