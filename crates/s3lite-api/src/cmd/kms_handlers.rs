//! The KMS API (`/api/v1/kms/...`): status, metrics, APIs, version and the key calls, as native handlers (see
//! `rest_kit::admin`). Every call checks the KMS action with the SigV4 authentication of the administration API; the key
//! calls also check the action against the key name.
use super::rest_kit::{AdminCall, AdminErr, AdminResult};
use crate::cmd::resource;
use s3lite_ports::hubs::iam::RequestAuthorizer;
use s3lite_s3client::pkg::credentials;
use s3lite_services::cmd::{
    AppState, AuthPorts, BucketPolicyQueries, HostPorts, KmsAccess, PoolDecommissionControl,
    ReqHead, SrDepsPorts, get_condition_values, metrics, validate_admin_signature_with,
};
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_INTERNAL_ERROR, ERR_KMS_NOT_CONFIGURED};
use s3lite_xl_storage::cmd::rename;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::auth;
use crate::internal::kms;
use crate::admin_types;
use crate::pkg::policy;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use subtle::ConstantTimeEq;

/// The handlers of the KMS API.
#[derive(Clone, Copy)]
pub struct KmsAPIHandlers {
    /// The process state the handlers read (an explicit dependency, not a process-wide accessor).
    pub app: &'static AppState,
    /// The ports of the node facts and the configuration snapshots this handler set reads (DOS-106).
    pub host: HostPorts<'static>,
}

impl KmsAPIHandlers {
    /// The handler set over a process state (the ports are taken from it once).
    pub fn of(app: &'static AppState) -> Self {
        Self { app, host: app.host_ports() }
    }
}

impl KmsAPIHandlers {
    /// The KMS of the server, or the reply that says there is none.
    fn kms(&self, call: &AdminCall) -> std::result::Result<Arc<kms::KMS>, AdminErr> {
        self.host.kms.kms().ok_or_else(|| call.fail(ERR_KMS_NOT_CONFIGURED))
    }

    /// The caller of a request for which the action was already checked, and whether it is the owner: what the checks of
    /// the action on a key name need. The signature was verified by that check; a caller that is not known is no one, and
    /// nothing is allowed to no one.
    async fn caller(&self, call: &AdminCall) -> (auth::Credentials, bool) {
        let (cred, owner, _signature) = validate_admin_signature_with(&call.auth_ctx(), &call.ctx, &call.head, "").await;
        (cred, owner)
    }

    // KMSStatusHandler - GET /api/v1/kms/status
    pub(crate) async fn kms_status_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::KMS_STATUS_ACTION).await?;
        let stat = self.kms(&call)?.status().await.map_err(|error| call.fail_text(ERR_INTERNAL_ERROR, &error.to_string()))?;
        call.ok_json(&stat)
    }

    // KMSMetricsHandler - GET /api/v1/kms/metrics
    pub(crate) async fn kms_metrics_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::KMS_METRICS_ACTION).await?;
        // The counters of the KMS are in memory: they are always there.
        let metrics = self.kms(&call)?.metrics().await.expect("the metrics of the KMS");
        call.ok_json(&metrics)
    }

    // KMSAPIsHandler - GET /api/v1/kms/apis
    pub(crate) async fn kmsap_is_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::KMSAPI_ACTION).await?;
        let apis = self.kms(&call)?.ap_is().await.map_err(|error| call.fail_err(&error))?;
        call.ok_json(&apis)
    }

    // KMSVersionHandler - GET /api/v1/kms/version
    pub async fn kms_version_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::KMS_VERSION_ACTION).await?;
        let version = self.kms(&call)?.version().await.map_err(|error| call.fail_err(&error))?;
        call.ok_json(&VersionResponse { version: version })
    }

    // KMSCreateKeyHandler - POST /api/v1/kms/keys/{key-id}
    pub(crate) async fn kms_create_key_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::KMS_CREATE_KEY_ACTION).await?;
        let gkms = self.kms(&call)?;
        let key_id = call.form("key-id");
        // Ensure policy allows the user to create this key name
        let (credentials, owner) = self.caller(&call).await;
        if !self.check_kms_action_allowed(&call.head, (owner, &credentials), policy::KMS_CREATE_KEY_ACTION, &key_id).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        gkms.create_key(&kms::CreateKeyRequest { name: key_id }).await.map_err(|error| call.fail_err(&error))?;
        call.ok()
    }

    // KMSListKeysHandler - GET /api/v1/kms/keys?pattern=<pattern>
    pub(crate) async fn kms_list_keys_handler(&self, call: AdminCall) -> AdminResult {
        // This only checks if the action (kms:ListKeys) is allowed, it does not check each key name against the policy
        // resources. That is done below, once the KMS has listed the key names.
        call.auth(policy::KMS_LIST_KEYS_ACTION).await?;
        let gkms = self.kms(&call)?;
        let (all_keys, _) = gkms.list_keys(&mut kms::ListRequest { prefix: call.form("pattern"), ..Default::default() }).await.map_err(|error| call.fail_err(&error))?;
        let (credentials, owner) = self.caller(&call).await;
        // For each key name, check whether the policy grants permission for the user to list it; keep the allowed keys.
        let mut allowed = Vec::with_capacity(all_keys.len());
        for key in all_keys {
            if self.check_kms_action_allowed(&call.head, (owner, &credentials), policy::KMS_LIST_KEYS_ACTION, &key.name).await {
                allowed.push(key);
            }
        }
        call.ok_json(&allowed)
    }

    // KMSKeyStatusHandler - GET /api/v1/kms/keys/{key-id}/status
    pub(crate) async fn kms_key_status_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::KMS_KEY_STATUS_ACTION).await?;
        let gkms = self.kms(&call)?;
        let key_id = call.var("key-id");
        // Ensure policy allows the user to get this key's status
        let (credentials, owner) = self.caller(&call).await;
        if !self.check_kms_action_allowed(&call.head, (owner, &credentials), policy::KMS_KEY_STATUS_ACTION, &key_id).await {
            return Err(call.fail(ERR_ACCESS_DENIED));
        }
        let mut response = admin_types::KMSKeyStatus { key_id: key_id.clone(), ..Default::default() };
        probe_kms_key(&gkms, &key_id, &mut response).await;
        call.ok_json(&response)
    }
}

/// Generates a data key with the KMS, decrypts it again and compares: what failed is reported in the status.
pub(crate) async fn probe_kms_key(gkms: &kms::KMS, key_id: &str, response: &mut admin_types::KMSKeyStatus) {
    let kms_context: kms::Context = kms::Context::from([("s3.lite admin API".to_string(), "KMSKeyStatusHandler".to_string())]); // Context for a test key operation
    // 1. Generate a new key using the KMS.
    let key = match gkms.generate_key(&mut kms::GenerateKeyRequest { name: key_id.to_string(), associated_data: kms_context.clone() }).await {
        Ok(key) => key,
        Err(error) => return response.encryption_err = error.to_string(),
    };
    // 2. Verify that we can indeed decrypt the (encrypted) key
    let request = kms::DecryptRequest { name: key.key_id.clone(), ciphertext: key.ciphertext.clone(), associated_data: kms_context, ..Default::default() };
    match gkms.decrypt(&request).await {
        Err(error) => response.decryption_err = error.to_string(),
        // 3. Compare generated key with decrypted key
        Ok(decrypted_key) if key.plaintext.ct_eq(&decrypted_key).unwrap_u8() != 1 => {
            response.decryption_err = "The generated and the decrypted data key do not match".to_string();
        }
        Ok(_) => {}
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "versionResponse")]
pub(crate) struct VersionResponse {
    #[serde(rename = "version")]
    pub version: String,
}

// checkKMSActionAllowed checks for authorization for a specific action on a resource.
impl KmsAPIHandlers {
    pub(crate) async fn check_kms_action_allowed(&self, head: &ReqHead, who: (bool, &auth::Credentials), action: policy::KMSAction, resource: &str) -> bool {
        let (owner, cred) = who;
        self.app.iam.iam_sys.is_allowed(policy::Args {
            account_name: cred.access_key.clone(),
            groups: cred.groups.clone(),
            action: policy::Action::from(action),
            condition_values: get_condition_values(&self.app.iam, head, "", cred),
            is_owner: owner,
            claims: cred.claims.clone(),
            bucket_name: resource.to_string(), // overloading BucketName as that's what the policy engine uses to assemble a Resource.
            ..Default::default()
        }).await
    }
}
