//! The KMS API (`/api/v1/kms/...`): status, metrics, APIs, version and the key calls, as native handlers (see
//! `rest_kit::admin`). Every call checks the KMS action with the SigV4 authentication of the administration API; the key
//! calls also check the action against the key name.
use super::rest_kit::{AdminCall, AdminErr, AdminResult};
use super::*;
use crate::internal::auth;
use crate::internal::kms;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;
use subtle::ConstantTimeEq;

/// The handlers of the KMS API.
#[derive(Clone, Copy)]
pub struct kmsAPIHandlers {
    /// The process state the handlers read (an explicit dependency, not a process-wide accessor).
    pub app: &'static AppState,
}

impl kmsAPIHandlers {
    /// The KMS of the server, or the reply that says there is none.
    fn kms(&self, c: &AdminCall) -> std::result::Result<Arc<kms::KMS>, AdminErr> {
        self.app.cfg.kms.read().clone().ok_or_else(|| c.fail(ErrKMSNotConfigured))
    }

    /// The caller of a request for which the action was already checked, and whether it is the owner: what the checks of
    /// the action on a key name need.
    async fn caller(&self, c: &AdminCall) -> std::result::Result<(auth::Credentials, bool), AdminErr> {
        let (cred, owner, s3Err) = validateAdminSignatureWith(&c.auth_ctx(), &c.ctx, &c.head, "").await;
        if s3Err != ErrNone {
            return Err(c.fail(s3Err));
        }
        Ok((cred, owner))
    }

    // KMSStatusHandler - GET /api/v1/kms/status
    pub(crate) async fn KMSStatusHandler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::KMSStatusAction).await?;
        let stat = self.kms(&c)?.Status().await.map_err(|err| c.fail_text(ErrInternalError, &err.to_string()))?;
        c.ok_json(&stat)
    }

    // KMSMetricsHandler - GET /api/v1/kms/metrics
    pub(crate) async fn KMSMetricsHandler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::KMSMetricsAction).await?;
        let metrics = self.kms(&c)?.Metrics().await.map_err(|err| c.fail_err(&err))?;
        c.ok_json(&metrics)
    }

    // KMSAPIsHandler - GET /api/v1/kms/apis
    pub(crate) async fn KMSAPIsHandler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::KMSAPIAction).await?;
        let apis = self.kms(&c)?.APIs().await.map_err(|err| c.fail_err(&err))?;
        c.ok_json(&apis)
    }

    // KMSVersionHandler - GET /api/v1/kms/version
    pub async fn KMSVersionHandler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::KMSVersionAction).await?;
        let version = self.kms(&c)?.Version().await.map_err(|err| c.fail_err(&err))?;
        c.ok_json(&versionResponse { Version: version })
    }

    // KMSCreateKeyHandler - POST /api/v1/kms/keys/{key-id}
    pub(crate) async fn KMSCreateKeyHandler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::KMSCreateKeyAction).await?;
        let gkms = self.kms(&c)?;
        let keyID = c.form("key-id");
        // Ensure policy allows the user to create this key name
        let (cred, owner) = self.caller(&c).await?;
        if !self.checkKMSActionAllowed(&c.head, (owner, &cred), policy::KMSCreateKeyAction, &keyID).await {
            return Err(c.fail(ErrAccessDenied));
        }
        gkms.CreateKey(&kms::CreateKeyRequest { Name: keyID }).await.map_err(|err| c.fail_err(&err))?;
        c.ok()
    }

    // KMSListKeysHandler - GET /api/v1/kms/keys?pattern=<pattern>
    pub(crate) async fn KMSListKeysHandler(&self, c: AdminCall) -> AdminResult {
        // This only checks if the action (kms:ListKeys) is allowed, it does not check each key name against the policy
        // resources. That is done below, once the KMS has listed the key names.
        c.auth(policy::KMSListKeysAction).await?;
        let gkms = self.kms(&c)?;
        let (allKeys, _) = gkms.ListKeys(&mut kms::ListRequest { Prefix: c.form("pattern"), ..Default::default() }).await.map_err(|err| c.fail_err(&err))?;
        let (cred, owner) = self.caller(&c).await?;
        // For each key name, check whether the policy grants permission for the user to list it; keep the allowed keys.
        let mut allowed = Vec::with_capacity(allKeys.len());
        for key in allKeys {
            if self.checkKMSActionAllowed(&c.head, (owner, &cred), policy::KMSListKeysAction, &key.Name).await {
                allowed.push(key);
            }
        }
        c.ok_json(&allowed)
    }

    // KMSKeyStatusHandler - GET /api/v1/kms/keys/{key-id}/status
    pub(crate) async fn KMSKeyStatusHandler(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::KMSKeyStatusAction).await?;
        let gkms = self.kms(&c)?;
        let keyID = Some(c.form("key-id")).filter(|k| !k.is_empty()).unwrap_or_else(|| gkms.DefaultKey.clone());
        // Ensure policy allows the user to get this key's status
        let (cred, owner) = self.caller(&c).await?;
        if !self.checkKMSActionAllowed(&c.head, (owner, &cred), policy::KMSKeyStatusAction, &keyID).await {
            return Err(c.fail(ErrAccessDenied));
        }
        let mut response = admin_types::KMSKeyStatus { KeyID: keyID.clone(), ..Default::default() };
        probeKMSKey(&gkms, &keyID, &mut response).await;
        c.ok_json(&response)
    }
}

/// Generates a data key with the KMS, decrypts it again and compares: what failed is reported in the status.
pub(crate) async fn probeKMSKey(gkms: &kms::KMS, keyID: &str, response: &mut admin_types::KMSKeyStatus) {
    let kmsContext: kms::Context = kms::Context::from([("s3.lite admin API".to_string(), "KMSKeyStatusHandler".to_string())]); // Context for a test key operation
    // 1. Generate a new key using the KMS.
    let key = match gkms.GenerateKey(&mut kms::GenerateKeyRequest { Name: keyID.to_string(), AssociatedData: kmsContext.clone() }).await {
        Ok(key) => key,
        Err(err) => return response.EncryptionErr = err.to_string(),
    };
    // 2. Verify that we can indeed decrypt the (encrypted) key
    let request = kms::DecryptRequest { Name: key.KeyID.clone(), Ciphertext: key.Ciphertext.clone(), AssociatedData: kmsContext, ..Default::default() };
    match gkms.Decrypt(&request).await {
        Err(err) => response.DecryptionErr = err.to_string(),
        // 3. Compare generated key with decrypted key
        Ok(decryptedKey) if key.Plaintext.ct_eq(&decryptedKey).unwrap_u8() != 1 => {
            response.DecryptionErr = "The generated and the decrypted data key do not match".to_string();
        }
        Ok(_) => {}
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct versionResponse {
    #[serde(rename = "version")]
    pub Version: String,
}

// checkKMSActionAllowed checks for authorization for a specific action on a resource.
impl kmsAPIHandlers {
    pub(crate) async fn checkKMSActionAllowed(&self, head: &ReqHead, who: (bool, &auth::Credentials), action: policy::KMSAction, resource: &str) -> bool {
        let (owner, cred) = who;
        self.app.iam.iam_sys.IsAllowed(policy::Args {
            AccountName: cred.AccessKey.clone(),
            Groups: cred.Groups.clone(),
            Action: policy::Action::from(action),
            ConditionValues: getConditionValues(&self.app.iam, head, "", cred),
            IsOwner: owner,
            Claims: cred.Claims.clone(),
            BucketName: resource.to_string(), // overloading BucketName as that's what the policy engine uses to assemble a Resource.
            ..Default::default()
        }).await
    }
}
