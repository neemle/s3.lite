//! PORT OF go-src/cmd/kms-handlers.go (328 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::auth;
use crate::internal::http as xhttp;
use crate::internal::kms;
use crate::internal::logger;
use crate::madmin;
use crate::pkg::policy;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use subtle::ConstantTimeEq;

impl kmsAPIHandlers {
    // KMSStatusHandler - GET /minio/kms/v1/status
    pub async fn KMSStatusHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "KMSStatus");
        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let a = self.auth(); move |r| mustGetClaimsFromTokenWith(&a, r) }, &[]);
        let (objectAPI, _) = validateAdminReq(&ctx, w, r, &[policy::KMSStatusAction]).await;
        if objectAPI.is_none() {
            return;
        }

        let gkms = self.app.cfg.kms.read().clone();
        if gkms.is_none() {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrKMSNotConfigured), &r.URL);
            return;
        }
        let gkms = gkms.unwrap();

        let stat = match gkms.Status().await {
            Ok(stat) => stat,
            Err(err) => {
                writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
                return;
            }
        };
        let resp = match serde_json::to_vec(&stat) {
            Ok(resp) => resp,
            Err(err) => {
                writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
                return;
            }
        };
        writeSuccessResponseJSON(w, &resp);
    }

    // KMSMetricsHandler - GET /minio/kms/v1/metrics
    pub async fn KMSMetricsHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "KMSMetrics");
        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let a = self.auth(); move |r| mustGetClaimsFromTokenWith(&a, r) }, &[]);

        let (objectAPI, _) = validateAdminReq(&ctx, w, r, &[policy::KMSMetricsAction]).await;
        if objectAPI.is_none() {
            return;
        }

        let gkms = self.app.cfg.kms.read().clone();
        if gkms.is_none() {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrKMSNotConfigured), &r.URL);
            return;
        }
        let gkms = gkms.unwrap();

        let metrics = match gkms.Metrics().await {
            Ok(metrics) => metrics,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
                return;
            }
        };
        match serde_json::to_vec(&metrics) {
            Err(err) => {
                writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
            }
            Ok(res) => {
                writeSuccessResponseJSON(w, &res);
            }
        }
    }

    // KMSAPIsHandler - GET /minio/kms/v1/apis
    pub async fn KMSAPIsHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "KMSAPIs");
        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let a = self.auth(); move |r| mustGetClaimsFromTokenWith(&a, r) }, &[]);

        let (objectAPI, _) = validateAdminReq(&ctx, w, r, &[policy::KMSAPIAction]).await;
        if objectAPI.is_none() {
            return;
        }

        let gkms = self.app.cfg.kms.read().clone();
        if gkms.is_none() {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrKMSNotConfigured), &r.URL);
            return;
        }
        let gkms = gkms.unwrap();

        let apis = match gkms.APIs().await {
            Ok(apis) => apis,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
                return;
            }
        };
        match serde_json::to_vec(&apis) {
            Err(err) => {
                writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
            }
            Ok(res) => {
                writeSuccessResponseJSON(w, &res);
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct versionResponse {
    #[serde(rename = "version")]
    pub Version: String,
}

impl kmsAPIHandlers {
    // KMSVersionHandler - GET /minio/kms/v1/version
    pub async fn KMSVersionHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "KMSVersion");
        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let a = self.auth(); move |r| mustGetClaimsFromTokenWith(&a, r) }, &[]);

        let (objectAPI, _) = validateAdminReq(&ctx, w, r, &[policy::KMSVersionAction]).await;
        if objectAPI.is_none() {
            return;
        }

        let gkms = self.app.cfg.kms.read().clone();
        if gkms.is_none() {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrKMSNotConfigured), &r.URL);
            return;
        }
        let gkms = gkms.unwrap();

        let version = match gkms.Version().await {
            Ok(version) => version,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
                return;
            }
        };
        let res = versionResponse { Version: version };
        let v = match serde_json::to_vec(&res) {
            Ok(v) => v,
            Err(err) => {
                writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
                return;
            }
        };
        writeSuccessResponseJSON(w, &v);
    }

    // KMSCreateKeyHandler - POST /minio/kms/v1/key/create?key-id=<master-key-id>
    pub async fn KMSCreateKeyHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        // If env variable S3LITE_KMS_SECRET_KEY is populated, prevent creation of new keys
        let ctx = newContext(r, w, "KMSCreateKey");
        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let a = self.auth(); move |r| mustGetClaimsFromTokenWith(&a, r) }, &[]);

        let (objectAPI, _) = validateAdminReq(&ctx, w, r, &[policy::KMSCreateKeyAction]).await;
        if objectAPI.is_none() {
            return;
        }

        let gkms = self.app.cfg.kms.read().clone();
        if gkms.is_none() {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrKMSNotConfigured), &r.URL);
            return;
        }
        let gkms = gkms.unwrap();

        let keyID = r.Form.Get("key-id");

        // Ensure policy allows the user to create this key name
        let (cred, owner, s3Err) = validateAdminSignatureWith(&self.auth(), &ctx, r, "").await;
        if s3Err != ErrNone {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(s3Err), &r.URL);
            return;
        }
        if !self.checkKMSActionAllowed(r, (owner, &cred), policy::KMSCreateKeyAction, &keyID).await {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrAccessDenied), &r.URL);
            return;
        }

        if let Err(err) = gkms.CreateKey(&kms::CreateKeyRequest { Name: keyID.clone() }).await {
            writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
            return;
        }
        writeSuccessResponseHeadersOnly(w);
    }

    // KMSListKeysHandler - GET /minio/kms/v1/key/list?pattern=<pattern>
    pub async fn KMSListKeysHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "KMSListKeys");
        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let a = self.auth(); move |r| mustGetClaimsFromTokenWith(&a, r) }, &[]);

        // This only checks if the action (kms:ListKeys) is allowed, it does not check
        // each key name against the policy's Resources. We check that below, once
        // we have the list of key names from the KMS.
        let (objectAPI, _) = validateAdminReq(&ctx, w, r, &[policy::KMSListKeysAction]).await;
        if objectAPI.is_none() {
            return;
        }

        let gkms = self.app.cfg.kms.read().clone();
        if gkms.is_none() {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrKMSNotConfigured), &r.URL);
            return;
        }
        let gkms = gkms.unwrap();
        let (mut allKeys, _) = match gkms.ListKeys(&mut kms::ListRequest {
            Prefix: r.Form.Get("pattern"),
            ..Default::default()
        }).await {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
                return;
            }
        };

        // Get the cred and owner for checking authz below.
        let (cred, owner, s3Err) = validateAdminSignatureWith(&self.auth(), &ctx, r, "").await;
        if s3Err != ErrNone {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(s3Err), &r.URL);
            return;
        }

        // Now we have all the key names, for each of them, check whether the policy grants permission for
        // the user to list it. Filter in place to leave only allowed keys.
        let mut n = 0;
        for i in 0..allKeys.len() {
            if self.checkKMSActionAllowed(r, (owner, &cred), policy::KMSListKeysAction, &allKeys[i].Name).await {
                allKeys.swap(n, i);
                n += 1;
            }
        }
        allKeys.truncate(n);

        match serde_json::to_vec(&allKeys) {
            Err(err) => {
                writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
            }
            Ok(res) => {
                writeSuccessResponseJSON(w, &res);
            }
        }
    }

    // KMSKeyStatusHandler - GET /minio/kms/v1/key/status?key-id=<master-key-id>
    pub async fn KMSKeyStatusHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "KMSKeyStatus");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let a = self.auth(); move |r| mustGetClaimsFromTokenWith(&a, r) }, &[]);
        let (objectAPI, _) = validateAdminReq(&ctx, w, r, &[policy::KMSKeyStatusAction]).await;
        if objectAPI.is_none() {
            return;
        }

        let gkms = self.app.cfg.kms.read().clone();
        if gkms.is_none() {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrKMSNotConfigured), &r.URL);
            return;
        }
        let gkms = gkms.unwrap();

        let mut keyID = r.Form.Get("key-id");
        if keyID == "" {
            keyID = gkms.DefaultKey.clone();
        }
        let mut response = madmin::KMSKeyStatus {
            KeyID: keyID.clone(),
            ..Default::default()
        };

        // Ensure policy allows the user to get this key's status
        let (cred, owner, s3Err) = validateAdminSignatureWith(&self.auth(), &ctx, r, "").await;
        if s3Err != ErrNone {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(s3Err), &r.URL);
            return;
        }
        if !self.checkKMSActionAllowed(r, (owner, &cred), policy::KMSKeyStatusAction, &keyID).await {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrAccessDenied), &r.URL);
            return;
        }

        let kmsContext: kms::Context = kms::Context::from([("s3.lite admin API".to_string(), "KMSKeyStatusHandler".to_string())]); // Context for a test key operation
        // 1. Generate a new key using the KMS.
        let key = match gkms.GenerateKey(&mut kms::GenerateKeyRequest { Name: keyID.clone(), AssociatedData: kmsContext.clone() }).await {
            Ok(key) => key,
            Err(err) => {
                response.EncryptionErr = err.to_string();
                let resp = match serde_json::to_vec(&response) {
                    Ok(resp) => resp,
                    Err(err) => {
                        writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
                        return;
                    }
                };
                writeSuccessResponseJSON(w, &resp);
                return;
            }
        };

        // 2. Verify that we can indeed decrypt the (encrypted) key
        let decryptedKey = match gkms.Decrypt(&kms::DecryptRequest {
            Name: key.KeyID.clone(),
            Ciphertext: key.Ciphertext.clone(),
            AssociatedData: kmsContext.clone(),
            ..Default::default()
        }).await {
            Ok(k) => k,
            Err(err) => {
                response.DecryptionErr = err.to_string();
                let resp = match serde_json::to_vec(&response) {
                    Ok(resp) => resp,
                    Err(err) => {
                        writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
                        return;
                    }
                };
                writeSuccessResponseJSON(w, &resp);
                return;
            }
        };

        // 3. Compare generated key with decrypted key
        if key.Plaintext.ct_eq(&decryptedKey).unwrap_u8() != 1 {
            response.DecryptionErr = "The generated and the decrypted data key do not match".to_string();
            let resp = match serde_json::to_vec(&response) {
                Ok(resp) => resp,
                Err(err) => {
                    writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
                    return;
                }
            };
            writeSuccessResponseJSON(w, &resp);
            return;
        }

        let resp = match serde_json::to_vec(&response) {
            Ok(resp) => resp,
            Err(err) => {
                writeCustomErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInternalError), &err.to_string(), &r.URL);
                return;
            }
        };
        writeSuccessResponseJSON(w, &resp);
    }
}

// checkKMSActionAllowed checks for authorization for a specific action on a resource.
impl kmsAPIHandlers {
    pub async fn checkKMSActionAllowed(&self, r: &Request, who: (bool, &auth::Credentials), action: policy::KMSAction, resource: &str) -> bool {
        let (owner, cred) = who;
        self.app.iam.iam_sys.IsAllowed(policy::Args {
            AccountName: cred.AccessKey.clone(),
            Groups: cred.Groups.clone(),
            Action: policy::Action::from(action),
            ConditionValues: getConditionValues(r, "", cred),
            IsOwner: owner,
            Claims: cred.Claims.clone(),
            BucketName: resource.to_string(), // overloading BucketName as that's what the policy engine uses to assemble a Resource.
            ..Default::default()
        }).await
    }
}
