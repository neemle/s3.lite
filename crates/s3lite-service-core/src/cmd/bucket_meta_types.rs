//! Vocabulary of the bucket meta context that the core and the crates below it share.
#![warn(unused_must_use)]
use super::*;


use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use crate::cmd::delete_config;
use crate::cmd::parse_bucket_target_config;
use crate::cmd::read_config_with_metadata;
use crate::cmd::save_config;
use s3lite_xmlio as xml;
use crate::cmd::BucketsState;
use crate::cmd::BUCKET_LIFECYCLE_CONFIG;
use crate::cmd::BUCKET_NOTIFICATION_CONFIG;
use crate::cmd::BUCKET_REPLICATION_CONFIG;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use anyhow::Error;
use s3lite_msgp as msgp;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::AppState;
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::BucketOptions;
use s3lite_etcd::cmd::ConfigError;
use serde::Deserialize;
use std::collections::HashMap;
use s3lite_types::domain::types::RequestError;
use anyhow::Result;
use serde::Serialize;
use anyhow::anyhow;
use crate::cmd::internal_log_if;
use crate::cmd::internal_log_once_if;
use crate::cmd::read_config;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathx;
use s3lite_admin_types as admin_types;
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::cors;
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_bucket_rules::internal::bucket::versioning;
use crate::internal::event;
use crate::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_crypto::internal::crypto::Type;
use crate::cmd::BUCKET_TARGETS_FILE;
use crate::cmd::EncryptionError;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_types::cmd::rekey_metadata;
use s3lite_kernel::domain::kernel::gojson;
use s3lite_crypto::internal::crypto;
use s3lite_crypto::internal::kms;
use s3lite_sio as sio;
use std::collections::BTreeMap;
use crate::cmd::BUCKET_POLICY_CONFIG;
use crate::cmd::BUCKET_QUOTA_CONFIG_FILE;
use crate::cmd::BUCKET_SSE_CONFIG;
use crate::cmd::BUCKET_TAGGING_CONFIG;
use crate::cmd::BUCKET_VERSIONING_CONFIG;
use crate::cmd::OBJECT_LOCK_CONFIG;
use crate::cmd::parse_bucket_policy_strict_bytes;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::cmd::IamState;
use std::collections::HashSet;
use crate::cmd::ReqHead;
use crate::cmd::TagCtx;
use s3lite_auth::auth;
use crate::internal::http as xhttp;
use s3lite_policy::domain::policy::condition;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::AuthType;
use crate::cmd::AuthType::AuthTypePostPolicy;
use crate::cmd::AuthType::AuthTypePresigned;
use crate::cmd::AuthType::AuthTypePresignedV2;
use crate::cmd::AuthType::AuthTypeSigned;
use crate::cmd::AuthType::AuthTypeSignedV2;
use crate::cmd::AuthType::AuthTypeStreamingSigned;
use crate::cmd::AuthType::AuthTypeStreamingSignedTrailer;
use crate::cmd::AuthType::AuthTypeStreamingUnsignedTrailer;
use crate::cmd::SIGN_V2_ALGORITHM;
use crate::cmd::SIGN_V4_ALGORITHM;
use crate::cmd::header_or_query_value;
use chrono::SecondsFormat;
use s3lite_urlkit as url;
use crate::internal::handlers;

// BucketMetadata contains bucket metadata.
// When adding/removing fields, regenerate the marshal code using the go generate above.
// Only changing meaning of fields requires a version bump.
// bucketMetadataFormat refers to the format.
// bucketMetadataVersion can be used to track a rolling upgrade of a field.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketMetadata {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Created")]
    pub created: Timestamp,
    #[serde(rename = "LockEnabled")]
    pub lock_enabled: bool, // legacy not used anymore.
    #[serde(rename = "PolicyConfigJSON")]
    pub policy_config_json: Vec<u8>,
    #[serde(rename = "NotificationConfigXML")]
    pub notification_config_xml: Vec<u8>,
    #[serde(rename = "LifecycleConfigXML")]
    pub lifecycle_config_xml: Vec<u8>,
    #[serde(rename = "ObjectLockConfigXML")]
    pub object_lock_config_xml: Vec<u8>,
    #[serde(rename = "VersioningConfigXML")]
    pub versioning_config_xml: Vec<u8>,
    #[serde(rename = "EncryptionConfigXML")]
    pub encryption_config_xml: Vec<u8>,
    #[serde(rename = "TaggingConfigXML")]
    pub tagging_config_xml: Vec<u8>,
    #[serde(rename = "QuotaConfigJSON")]
    pub quota_config_json: Vec<u8>,
    #[serde(rename = "ReplicationConfigXML")]
    pub replication_config_xml: Vec<u8>,
    #[serde(rename = "BucketTargetsConfigJSON")]
    pub bucket_targets_config_json: Vec<u8>,
    #[serde(rename = "BucketTargetsConfigMetaJSON")]
    pub bucket_targets_config_meta_json: Vec<u8>,
    #[serde(rename = "CorsConfigXML")]
    pub cors_config_xml: Vec<u8>,

    #[serde(rename = "PolicyConfigUpdatedAt")]
    pub policy_config_updated_at: Timestamp,
    #[serde(rename = "ObjectLockConfigUpdatedAt")]
    pub object_lock_config_updated_at: Timestamp,
    #[serde(rename = "EncryptionConfigUpdatedAt")]
    pub encryption_config_updated_at: Timestamp,
    #[serde(rename = "TaggingConfigUpdatedAt")]
    pub tagging_config_updated_at: Timestamp,
    #[serde(rename = "QuotaConfigUpdatedAt")]
    pub quota_config_updated_at: Timestamp,
    #[serde(rename = "ReplicationConfigUpdatedAt")]
    pub replication_config_updated_at: Timestamp,
    #[serde(rename = "VersioningConfigUpdatedAt")]
    pub versioning_config_updated_at: Timestamp,
    #[serde(rename = "LifecycleConfigUpdatedAt")]
    pub lifecycle_config_updated_at: Timestamp,
    #[serde(rename = "NotificationConfigUpdatedAt")]
    pub notification_config_updated_at: Timestamp,
    #[serde(rename = "BucketTargetsConfigUpdatedAt")]
    pub bucket_targets_config_updated_at: Timestamp,
    #[serde(rename = "BucketTargetsConfigMetaUpdatedAt")]
    pub bucket_targets_config_meta_updated_at: Timestamp,
    #[serde(rename = "CorsConfigUpdatedAt")]
    pub cors_config_updated_at: Timestamp,
    // Add a new UpdatedAt field and update lastUpdate function

    // Unexported fields. Must be updated atomically.
    #[serde(skip)]
    pub policy_config: Option<Arc<policy::BucketPolicy>>,
    #[serde(skip)]
    pub notification_config: Option<Arc<event::Config>>,
    #[serde(skip)]
    pub lifecycle_config: Option<Arc<lifecycle::Lifecycle>>,
    #[serde(skip)]
    pub object_lock_config: Option<Arc<objectlock::Config>>,
    #[serde(skip)]
    pub versioning_config: Option<Arc<versioning::Versioning>>,
    #[serde(skip)]
    pub sse_config: Option<Arc<bucketsse::BucketSSEConfig>>,
    #[serde(skip)]
    pub tagging_config: Option<Arc<tags::Tags>>,
    #[serde(skip)]
    pub quota_config: Option<Arc<admin_types::BucketQuota>>,
    #[serde(skip)]
    pub replication_config: Option<Arc<replication::Config>>,
    #[serde(skip)]
    pub bucket_target_config: Option<Arc<admin_types::BucketTargets>>,
    #[serde(skip)]
    pub bucket_target_config_meta: HashMap<String, String>,
    #[serde(skip)]
    pub cors_config: Option<Arc<cors::Config>>,
    #[serde(skip)]
    pub cors_config_err: Option<s3lite_errkit::Shared>,
}

impl BucketMetadata {
    pub fn msgsize(&self) -> usize {
        // TODO(port): msgp computes an upper bound; this is a rough estimate
        512 + self.name.len() + self.policy_config_json.len() + self.notification_config_xml.len() + self.lifecycle_config_xml.len()
            + self.object_lock_config_xml.len() + self.versioning_config_xml.len() + self.encryption_config_xml.len()
            + self.tagging_config_xml.len() + self.quota_config_json.len() + self.replication_config_xml.len()
            + self.bucket_targets_config_json.len() + self.bucket_targets_config_meta_json.len() + self.cors_config_xml.len()
    }

    // Return the last update of this bucket metadata, which
    // means, the last update of any policy document.
    pub fn last_update(&self) -> Timestamp {
        [
            self.policy_config_updated_at,
            self.object_lock_config_updated_at,
            self.encryption_config_updated_at,
            self.tagging_config_updated_at,
            self.quota_config_updated_at,
            self.replication_config_updated_at,
            self.versioning_config_updated_at,
            self.lifecycle_config_updated_at,
            self.notification_config_updated_at,
            self.bucket_targets_config_updated_at,
            self.bucket_targets_config_meta_updated_at,
            self.cors_config_updated_at,
        ]
        .into_iter()
        .fold(Timestamp::default(), Timestamp::max)
    }

    // Versioning returns true if versioning is enabled
    pub fn versioning(&self) -> bool {
        self.lock_enabled || self.versioning_config.as_ref().is_some_and(|config| config.enabled()) || self.object_locking()
    }

    // ObjectLocking returns true if object locking is enabled
    pub fn object_locking(&self) -> bool {
        self.lock_enabled || self.object_lock_config.as_ref().is_some_and(|config| config.enabled())
    }

    // SetCreatedAt preserves the CreatedAt time for bucket across sites in site replication. It defaults to
    // creation time of bucket on this cluster in all other cases.
    pub fn set_created_at(&mut self, created_at: Timestamp) {
        if self.created.is_zero() {
            self.created = utc_now();
        }
        if !created_at.is_zero() {
            self.created = created_at;
        }
    }

    // Reads the file content of the bucket metadata: the format and version header, then the msgpack document.
    fn decode_file(&mut self, data: &[u8]) -> Result<()> {
        if data.len() <= 4 {
            return Err(anyhow!("loadBucketMetadata: no data"));
        }
        let format = u16::from_le_bytes([data[0], data[1]]);
        if format != BUCKET_METADATA_FORMAT {
            return Err(anyhow!("loadBucketMetadata: unknown format: {format}"));
        }
        let version = u16::from_le_bytes([data[2], data[3]]);
        if version != BUCKET_METADATA_VERSION {
            return Err(anyhow!("loadBucketMetadata: unknown version: {version}"));
        }
        msgp::decode_guard("BucketMetadata", || self.unmarshal_msg(&data[4..]).map(|_| ()))
    }
}

// BucketMetadataError - the bucket metadata system cannot answer yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum BucketMetadataError {
    #[error("bucket metadata migration lock unavailable")]
    BucketMetadataMigrationLockUnavailable,
    #[error("bucket metadata not initialized yet")]
    BucketMetadataNotInitialized,
}

pub static ENABLED_BUCKET_VERSIONING_CONFIG: LazyLock<Vec<u8>> = LazyLock::new(|| br#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status></VersioningConfiguration>"#.to_vec());

// Load - loads the metadata of bucket by name from ObjectLayer api.
// If an error is returned the returned metadata will be default initialized.
// TODO(port): Go returns (b, err) with both populated; Rust returns (b, Option<Error>).
pub async fn read_bucket_metadata(ctx: &Ctx, api: &Arc<dyn ObjectLayer>, name: &str) -> (BucketMetadata, Option<Error>) {
    if name.is_empty() {
        internal_log_if(ctx, anyhow!("bucket name cannot be empty"), &[logger::WARNING_KIND]);
        return (BucketMetadata::default(), Some(RequestError::InvalidArgument.into()));
    }
    let mut metadata = new_bucket_metadata(name);
    let config_file = pathx::join(&[BUCKET_META_PREFIX, name, BUCKET_METADATA_FILE]);
    let error = match read_config(ctx, api, &config_file).await {
        Ok(data) => metadata.decode_file(&data).err(),
        Err(error) => Some(error),
    };
    (metadata, error)
}

// decrypt bucket metadata if kms is configured.
pub async fn decrypt_bucket_metadata(cfg: HostPorts<'_>, input: &[u8], bucket: &str, metadata: &HashMap<String, String>, kms_context: kms::Context) -> Result<Vec<u8>> {
    let Some(kms_service) = cfg.kms.kms() else {
        return Err(EncryptionError::KMSNotConfigured.into());
    };
    // the map was persisted with whichever prefix of internal keys its writer used
    let mut metadata = metadata.clone();
    rekey_metadata(&mut metadata, MetaPrefix::S3lite);
    let (key_id, kms_key, sealed_key) = crypto::S3.parse_metadata(&metadata)?;
    let ext_key = kms_service.decrypt(&kms::DecryptRequest {
        name: key_id,
        ciphertext: kms_key,
        associated_data: kms_context,
        ..Default::default()
    }).await?;
    let mut object_key = crypto::ObjectKey::default();
    object_key.unseal(&ext_key, &sealed_key, &crypto::S3.string(), crypto::ObjectPath { bucket, object: "" })?;

    let mut outbuf: Vec<u8> = Vec::new();
    sio::decrypt(&mut outbuf, &mut std::io::Cursor::new(input), sio::Config { key: object_key.0.to_vec(), min_version: sio::VERSION20, ..Default::default() })?;
    Ok(outbuf)
}

pub fn local_bucket_config_updated_at(metadata: impl std::borrow::Borrow<BucketMetadata>, file: &str, now: Timestamp) -> Timestamp {
    let mut metadata: BucketMetadata = metadata.borrow().clone();
    let created = metadata.created;
    let (_, at) = replicated_bucket_config(&mut metadata, file);
    let at = *at.unwrap();
    let mut now = now;
    for lower in [created, at] {
        if !now.is_after(lower) {
            now = lower + std::time::Duration::from_nanos(1);
        }
    }
    now
}

pub fn get_condition_values(iam: &IamState, head: &ReqHead, lc: &str, cred: &auth::Credentials) -> HashMap<String, Vec<String>> {
    get_condition_values_with_existing_tags(iam, head, lc, cred, "")
}

/// The values the policy conditions of a request read (`aws:`, `s3:` and the claim keys), from the head of the request, the
/// credentials of the caller and the tags it is about to write or that the object already has.
pub fn get_condition_values_with_tags(iam: &IamState, head: &ReqHead, lc: &str, cred: &auth::Credentials, tags: TagCtx<'_>) -> HashMap<String, Vec<String>> {
    let mut values = ConditionValues::new(head);
    values.add_time_and_transport();
    values.add_identity(iam, cred);
    values.add_signature_kind();
    values.add_version();
    values.add_location(lc);
    values.add_storage_class();
    values.add_signature_age();
    values.add_content_sha256();
    values.add_tags(tags);
    values.add_object_lock();
    values.add_client_supplied();
    values.add_claims(cred);
    values.args
}

// getBucketQuotaSize returns the effective enforced hard-quota size.
pub fn get_bucket_quota_size(quota: Option<&admin_types::BucketQuota>) -> u64 {
    let Some(quota) = quota.filter(|candidate| candidate.type_ == admin_types::HARD_QUOTA) else {
        return 0;
    };
    if quota.size > 0 {
        return quota.size;
    }
    quota.quota
}

/// One change of a configuration file of a bucket, as the update of the bucket metadata takes it.
#[derive(Debug, Clone)]
pub struct BucketConfigChange<'change> {
    pub bucket: &'change str,
    pub file: &'change str,
    pub data: Vec<u8>,
    /// Whether the parsed configurations are built while the metadata loads for the change.
    pub parse: bool,
    /// Whether the data is derived from the stored lifecycle document: what remains of it after a deletion.
    pub lifecycle_delete: bool,
    /// The time stamp a site replication event carries.
    pub source_time: Option<Timestamp>,
}

impl<'change> BucketConfigChange<'change> {
    pub fn new(bucket: &'change str, file: &'change str, data: Vec<u8>) -> Self {
        Self { bucket, file, data, parse: true, lifecycle_delete: false, source_time: None }
    }

    /// The parsed configurations are not built for the change.
    pub fn unparsed(mut self) -> Self {
        self.parse = false;
        self
    }

    /// The change comes from a site replication event with this time stamp.
    pub fn at_source_time(mut self, source_time: Timestamp) -> Self {
        self.source_time = Some(source_time);
        self
    }
}

// bucketMetadataUpdate returns the committed snapshot to the caller. meta and
// updatedAt hold the saved state only when changed is true. Local writes always
// change state, because localBucketConfigUpdatedAt is strictly greater than the
// current field time, so their handlers can broadcast meta without rechecking.
#[derive(Default, Clone)]
pub struct BucketMetadataUpdate {
    pub meta: BucketMetadata,
    pub updated_at: Timestamp,
    pub changed: bool,
}

pub const BUCKET_METADATA_FORMAT: u16 = 1;

pub const BUCKET_METADATA_VERSION: u16 = 1;

pub const BUCKET_METADATA_FILE: &str = ".metadata.bin";

// newBucketMetadata creates BucketMetadata with the supplied name and Created to Now.
pub fn new_bucket_metadata(name: &str) -> BucketMetadata {
    BucketMetadata {
        name: name.to_string(),
        notification_config: Some(Arc::new(event::Config {
            xmlns: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(),
            ..Default::default()
        })),
        quota_config: Some(Arc::new(admin_types::BucketQuota::default())),
        versioning_config: Some(Arc::new(versioning::Versioning {
            xmlns: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(),
            ..Default::default()
        })),
        bucket_target_config: Some(Arc::new(admin_types::BucketTargets::default())),
        bucket_target_config_meta: HashMap::new(),
        ..Default::default()
    }
}

pub fn replicated_bucket_config<'a>(metadata: &'a mut BucketMetadata, file: &str) -> (Option<&'a mut Vec<u8>>, Option<&'a mut Timestamp>) {
    match file {
        BUCKET_POLICY_CONFIG => (Some(&mut metadata.policy_config_json), Some(&mut metadata.policy_config_updated_at)),
        BUCKET_TAGGING_CONFIG => (Some(&mut metadata.tagging_config_xml), Some(&mut metadata.tagging_config_updated_at)),
        BUCKET_SSE_CONFIG => (Some(&mut metadata.encryption_config_xml), Some(&mut metadata.encryption_config_updated_at)),
        BUCKET_QUOTA_CONFIG_FILE => (Some(&mut metadata.quota_config_json), Some(&mut metadata.quota_config_updated_at)),
        BUCKET_VERSIONING_CONFIG => (Some(&mut metadata.versioning_config_xml), Some(&mut metadata.versioning_config_updated_at)),
        OBJECT_LOCK_CONFIG => (Some(&mut metadata.object_lock_config_xml), Some(&mut metadata.object_lock_config_updated_at)),
        _ => (None, None),
    }
}

pub fn get_condition_values_with_existing_tags(iam: &IamState, head: &ReqHead, lc: &str, cred: &auth::Credentials, existing_tags: &str) -> HashMap<String, Vec<String>> {
    get_condition_values_with_tags(iam, head, lc, cred, TagCtx { existing: existing_tags, request: None })
}

/// The condition values of a request while they are collected: the head, its headers under their canonical names (the
/// headers the values were taken from are removed from them, the rest is offered as client supplied values), the kind of
/// authorization of the request and the values so far.
pub struct ConditionValues<'a> {
    pub head: &'a ReqHead,
    pub header: xhttp::hdr::GoMap,
    pub kind: AuthType,
    pub now: s3lite_time::Timestamp,
    pub args: HashMap<String, Vec<String>>,
}

impl<'a> ConditionValues<'a> {
    pub fn new(head: &'a ReqHead) -> Self {
        let header = xhttp::hdr::go_map(&head.headers);
        let kind = head.auth_type();
        ConditionValues { head, header, kind, now: utc_now(), args: HashMap::new() }
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.args.insert(key.to_string(), vec![value.into()]);
    }

    pub fn authorized(&self) -> bool {
        !xhttp::hdr::go_get(&self.header, xhttp::AUTHORIZATION).is_empty()
    }

    pub fn add_time_and_transport(&mut self) {
        self.set("CurrentTime", self.now.to_rfc3339_opts(SecondsFormat::Secs, true));
        self.set("EpochTime", self.now.timestamp().to_string());
        self.set("SecureTransport", self.head.secure.to_string());
        self.set("SourceIp", handlers::get_source_ip_raw(&self.head.source()));
        self.set("UserAgent", xhttp::hdr::go_get(&self.header, "User-Agent"));
        self.set("Referer", xhttp::hdr::go_get(&self.header, "Referer"));
    }

    pub fn add_identity(&mut self, iam: &IamState, cred: &auth::Credentials) {
        // For derived credentials, check the parent user's permissions.
        let username = if cred.is_temp() || cred.is_service_account() { cred.parent_user.clone() } else { cred.access_key.clone() };
        let principal = principal_type(&username, !cred.claims.is_empty(), username == iam.active_cred.read().access_key);
        self.set("principaltype", principal);
        self.set("userid", username.clone());
        self.set("username", username);
    }

    pub fn add_signature_kind(&mut self) {
        let authorized = self.authorized();
        self.set("signatureversion", signature_version(self.kind, authorized));
        self.set("authType", authentication_kind(self.kind, authorized));
    }

    // Match the version the object layer will act on: newContext and getOpts both TrimSpace this value, so leaving it
    // untrimmed here would let a padded ?versionId=V%20 present a different s3:versionid than the effective version.
    // Null conditions distinguish an absent key from a present key with an empty value: only a request that names a version
    // exposes s3:versionid.
    pub fn add_version(&mut self) {
        let mut vid = self.head.form().get_value(xhttp::VERSION_ID).trim().to_string();
        if vid.is_empty()
            && let Ok(u) = url::parse_text(&xhttp::hdr::go_get(&self.header, xhttp::AMZ_COPY_SOURCE)) {
            vid = u.query().get_value(xhttp::VERSION_ID).trim().to_string();
        }
        if !vid.is_empty() {
            self.set("versionid", vid);
        }
    }

    pub fn add_location(&mut self, lc: &str) {
        if !lc.is_empty() {
            self.set("LocationConstraint", lc);
        }
    }

    pub fn add_storage_class(&mut self) {
        if let (class, true) = header_or_query_value(&self.header, self.head.form(), xhttp::AMZ_STORAGE_CLASS) {
            self.set(&xhttp::AMZ_STORAGE_CLASS.to_lowercase(), class);
        }
    }

    // s3:signatureAge is derived from the presigned X-Amz-Date rather than from anything the verifier writes back:
    // PutObject and UploadPart authorize before they verify the signature, so a post-verification value is not yet
    // available on the first evaluation. The date is bound by the signature (doesPresignedSignatureMatch rebuilds and
    // compares it), so a forged date only changes the authorization outcome of a request that then fails verification. A date
    // that does not parse leaves the key absent; the verifier rejects the request as ErrMalformedPresignedDate.
    pub fn add_signature_age(&mut self) {
        if self.kind == AuthTypePresigned
            && let Ok(signed_date) = s3lite_time::Timestamp::parse_iso8601_basic(&self.head.form().get_value(xhttp::AMZ_DATE)) {
            self.set("signatureAge", (self.now - signed_date).num_milliseconds().to_string());
        }
    }

    // s3:x-amz-content-sha256 must name the payload hash the request is actually verified and enforced against, and only
    // one such value. Presence of the header controls whether the key exists at all (AWS documents that the query-string form
    // does not populate it), but the value comes from the same selection getContentSha256Cksum makes for verification: the
    // presigned query value takes precedence over the header, and a repeated header contributes only its first value.
    // Exposing every raw header value instead let a request satisfy a policy with a value the verifier never checked.
    pub fn add_content_sha256(&mut self) {
        if xhttp::hdr::go_has(&self.header, xhttp::AMZ_CONTENT_SHA256) {
            self.set(xhttp::AMZ_CONTENT_SHA256, declared_payload_sha256(self.head.form(), &self.header));
            xhttp::hdr::go_remove(&mut self.header, xhttp::AMZ_CONTENT_SHA256);
        }
    }

    pub fn add_tags(&mut self, tags: TagCtx<'_>) {
        let user_tags = tags.request.map_or_else(|| xhttp::hdr::go_get(&self.header, xhttp::AMZ_OBJECT_TAGGING), str::to_string);
        if !user_tags.is_empty()
            && let Ok(tag) = tags::parse_object_tags(&user_tags) {
            let tag_map = tag.to_map();
            for (k, v) in tag_map.iter() {
                self.set(&path_join(&["RequestObjectTag", k]), v.clone());
            }
            self.args.insert("RequestObjectTagKeys".to_string(), tag_map.keys().cloned().collect());
        }
        if !tags.existing.is_empty()
            && let Ok(tag) = tags::parse_object_tags(tags.existing) {
            for (k, v) in tag.to_map().iter() {
                self.set(&path_join(&["ExistingObjectTag", k]), v.clone());
            }
        }
    }

    pub fn add_object_lock(&mut self) {
        for obj_lock in [xhttp::AMZ_OBJECT_LOCK_MODE, xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE] {
            if let Some(values) = xhttp::hdr::go_values(&self.header, obj_lock) {
                self.args.insert(obj_lock.strip_prefix("X-Amz-").unwrap_or(obj_lock).to_string(), values.clone());
            }
            xhttp::hdr::go_remove(&mut self.header, obj_lock);
        }
    }

    // The two merges fold raw header and query values into the same map the server just filled in. Anything they add is
    // indistinguishable, to a condition, from a value the server derived - and they merge by appending, so a supplied entry
    // sits alongside the real one rather than replacing it. The source check keeps headers and query parameters in their
    // actual roles; isInternalConditionKey keeps both apart from server-derived values.
    pub fn add_client_supplied(&mut self) {
        merge_client_supplied(&mut self.args, self.header.iter(), CONDITION_VALUE_FROM_HEADER);
        merge_client_supplied(&mut self.args, self.head.form().iter(), CONDITION_VALUE_FROM_QUERY);
    }

    pub fn add_claims(&mut self, cred: &auth::Credentials) {
        // JWT specific values: all string claims (without an LDAP specific prefix)
        for (k, v) in cred.claims.iter() {
            if let Some(v_str) = v.as_str() {
                self.set(&k.strip_prefix("ldap").unwrap_or(k).to_lowercase(), v_str);
            }
        }
        // The groups claim could be a list, which makes the claim `jwt:groups` work; without it the groups of the
        // credentials are used.
        let listed = cred.claims.get("groups").and_then(|groups| groups.as_array()).map(|list| {
            list.iter().filter_map(|g| g.as_str().map(str::to_string)).collect::<Vec<String>>()
        });
        match listed {
            Some(groups) if !groups.is_empty() => {
                self.args.insert("groups".to_string(), groups);
            }
            _ if !self.args.contains_key("groups") && !cred.groups.is_empty() => {
                self.args.insert("groups".to_string(), cred.groups.clone());
            }
            _ => {}
        }
    }
}

pub const CONDITION_VALUE_FROM_HEADER: ConditionValueSource = 1 << 0;

pub const CONDITION_VALUE_FROM_QUERY: ConditionValueSource = 1 << 1;

pub type ConditionValueSource = u8;

pub fn accepts_condition_value_source(key: &str, source: ConditionValueSource) -> bool {
    let name = key.to_lowercase();
    let allowed = match CLIENT_SUPPLIED_CONDITION_KEYS.get(name.as_str()) {
        Some(a) => *a,
        None => return true,
    };
    if allowed & source == 0 {
        return false;
    }
    source != CONDITION_VALUE_FROM_QUERY || key == name
}

pub fn is_internal_condition_key(key: &str) -> bool {
    if INTERNAL_CONDITION_KEYS.contains(key) {
        return true;
    }
    for prefix in INTERNAL_CONDITION_KEY_PREFIXES.iter() {
        if key.starts_with(prefix) {
            return true;
        }
    }
    false
}

pub fn principal_type(username: &str, has_claims: bool, is_account: bool) -> &'static str {
    if username.is_empty() {
        "Anonymous"
    } else if is_account {
        "Account"
    } else if has_claims {
        "AssumedRole"
    } else {
        "User"
    }
}

// The signature algorithm a request is signed with (the values of the signatureversion condition key). The unsigned
// streaming form is also valid for a genuinely anonymous request: only header authentication exposes SigV4 values.
pub fn signature_version(kind: AuthType, authorized: bool) -> &'static str {
    match kind {
        AuthTypeSignedV2 | AuthTypePresignedV2 => SIGN_V2_ALGORITHM,
        AuthTypeSigned | AuthTypePresigned | AuthTypeStreamingSigned | AuthTypeStreamingSignedTrailer | AuthTypePostPolicy => SIGN_V4_ALGORITHM,
        AuthTypeStreamingUnsignedTrailer if authorized => SIGN_V4_ALGORITHM,
        _ => "",
    }
}

// How the request carries its authentication (the values of the authType condition key).
pub fn authentication_kind(kind: AuthType, authorized: bool) -> &'static str {
    match kind {
        AuthTypePresignedV2 | AuthTypePresigned => "REST-QUERY-STRING",
        AuthTypeSignedV2 | AuthTypeSigned | AuthTypeStreamingSigned | AuthTypeStreamingSignedTrailer => "REST-HEADER",
        AuthTypeStreamingUnsignedTrailer if authorized => "REST-HEADER",
        AuthTypePostPolicy => "POST",
        _ => "",
    }
}

// The payload hash the verification of the request is made against: the presigned query value (a presigned request is
// unsigned-payload unless it says otherwise) or the first value of the header (the hash of the empty body without it).
pub fn declared_payload_sha256(form: &url::Values, header: &xhttp::hdr::GoMap) -> String {
    let (default, value) = if form.contains_key(xhttp::AMZ_CREDENTIAL) {
        ("UNSIGNED-PAYLOAD", form.get(xhttp::AMZ_CONTENT_SHA256).or_else(|| xhttp::hdr::go_values(header, xhttp::AMZ_CONTENT_SHA256)))
    } else {
        ("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", xhttp::hdr::go_values(header, xhttp::AMZ_CONTENT_SHA256))
    };
    value.and_then(|v| v.first()).map_or_else(|| default.to_string(), String::clone)
}

pub fn merge_client_supplied<'a>(args: &mut HashMap<String, Vec<String>>, entries: impl Iterator<Item = (&'a String, &'a Vec<String>)>, source: ConditionValueSource) {
    for (key, values) in entries {
        if key.eq_ignore_ascii_case(xhttp::AMZ_OBJECT_TAGGING) || key.eq_ignore_ascii_case(xhttp::AMZ_STORAGE_CLASS) {
            continue;
        }
        if !accepts_condition_value_source(key, source) || is_internal_condition_key(key) {
            continue;
        }
        args.entry(key.clone()).or_default().extend(values.iter().cloned());
    }
}

// clientSuppliedConditionKeys records where each request-derived condition
// value actually comes from. Most x-amz-* values are headers, list parameters
// are query-only, and storage class retains the compatible query form consumed
// by object operations.
pub static CLIENT_SUPPLIED_CONDITION_KEYS: LazyLock<HashMap<&'static str, ConditionValueSource>> = LazyLock::new(|| {
    let mut m: HashMap<&'static str, ConditionValueSource> = HashMap::new();
    m.insert("prefix", CONDITION_VALUE_FROM_QUERY);
    m.insert("delimiter", CONDITION_VALUE_FROM_QUERY);
    m.insert("max-keys", CONDITION_VALUE_FROM_QUERY);
    // AWS explicitly excludes the query-string form from this policy key,
    // even though s3.lite may consume it separately while verifying a presign.
    m.insert("x-amz-content-sha256", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-copy-source", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-metadata-directive", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-server-side-encryption", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-server-side-encryption-aws-kms-key-id", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-server-side-encryption-customer-algorithm", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-storage-class", CONDITION_VALUE_FROM_HEADER | CONDITION_VALUE_FROM_QUERY);
    m
});

// internalConditionKeys holds every other name a condition key can resolve to.
// Those name values s3.lite derives for itself - identity from the credential,
// time from the clock, transport from the connection - and a request must never
// write one, whether or not the server populated it this time round: a name the
// server left empty is as forgeable as one it filled in, and the condition
// reading it cannot tell the difference.
//
// Deriving the set from the condition keys rather than from what
// getConditionValues writes is what makes it complete. The engine reads by key
// name, so the key list is the attack surface; enumerating the writes misses
// every key the server has no value for, which is most of jwt: and ldap:. It
// also defaults new upstream keys to reserved, which is the safe direction.
//
// Reserving a name only removes it from the condition map. Request handling is
// untouched - a handler still reads its own query parameters and headers.
//
// aws:SourceIp is still only as trustworthy as the forwarding headers it is
// computed from, see the note on GetSourceIPFromHeaders.
pub static INTERNAL_CONDITION_KEYS: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let mut keys: HashSet<String> = HashSet::with_capacity(2 * condition::ALL_SUPPORTED_KEYS.len());
    for key_name in condition::ALL_SUPPORTED_KEYS.iter() {
        let name = key_name.to_key().name();
        if CLIENT_SUPPLIED_CONDITION_KEYS.contains_key(name.as_str()) {
            continue;
        }
        // A condition key resolves against its exact name and falls back to the
        // canonical MIME form, so both spellings have to be held. This is also
        // what covers object lock, stored as Object-Lock-Mode and read as
        // s3:object-lock-mode.
        keys.insert(name.clone());
        keys.insert(xhttp::hdr::canonical_key(&name));
    }
    keys
});

// Tag conditions name one tag key each, so the variable forms are reserved by
// prefix; the bare names come from the loop above.
pub const INTERNAL_CONDITION_KEY_PREFIXES: [&str; 2] = ["ExistingObjectTag/", "RequestObjectTag/"];

impl BucketMetadata {
    // parseAllConfigs will parse all configs and populate the private fields.
    // The first error encountered is returned.
    pub async fn parse_all_configs(&mut self, cfg: HostPorts<'_>) -> Result<()> {
        self.parse_policy_to_cors()?;
        self.parse_object_lock_to_replication()?;

        let targets = if self.bucket_targets_config_json.is_empty() {
            admin_types::BucketTargets::default()
        } else {
            parse_bucket_target_config(cfg, &self.name, &self.bucket_targets_config_json, &self.bucket_targets_config_meta_json).await?.unwrap_or_default()
        };
        self.bucket_target_config = Some(Arc::new(targets));
        Ok(())
    }

    fn parse_policy_to_cors(&mut self) -> Result<()> {
        self.policy_config = parse_present(&self.policy_config_json, |document| policy::parse_bucket_policy_config(document, &self.name))?;
        if !self.notification_config_xml.is_empty() {
            self.notification_config = Some(Arc::new(xml::unmarshal(&self.notification_config_xml)?));
        }
        self.lifecycle_config = parse_present(&self.lifecycle_config_xml, |document| lifecycle::parse_lifecycle_config(document))?;
        self.parse_encryption_config()?;
        self.tagging_config = parse_present(&self.tagging_config_xml, |document| tags::parse_bucket_xml(document))?;
        self.parse_cors_config();
        Ok(())
    }

    fn parse_object_lock_to_replication(&mut self) -> Result<()> {
        self.object_lock_config = parse_present(&self.object_lock_config_xml, |mut document| objectlock::parse_object_lock_config(&mut document))?;
        self.versioning_config_xml = effective_bucket_versioning(&self.versioning_config_xml, self.object_lock_config.is_some());
        if let Some(versioning_config) = parse_present(&self.versioning_config_xml, |mut document| versioning::parse_config(&mut document))? {
            self.versioning_config = Some(versioning_config);
        }
        if !self.quota_config_json.is_empty() {
            self.quota_config = Some(Arc::new(parse_bucket_quota(&self.name, &self.quota_config_json)?));
        }
        self.replication_config = parse_present(&self.replication_config_xml, |mut document| replication::parse_config(&mut document))?;
        Ok(())
    }

    fn parse_encryption_config(&mut self) -> Result<()> {
        self.sse_config = None;
        if self.encryption_config_xml.is_empty() {
            return Ok(());
        }
        let sse_config = bucketsse::parse_bucket_sse_config(self.encryption_config_xml.as_slice())?;
        // Rust builds before DOS-83 wrote the root element as <BucketSSEConfig>, which Go cannot load (rollback):
        // normalise the in-memory bytes so that the next metadata save writes <ServerSideEncryptionConfiguration>.
        if self.encryption_config_xml.starts_with(b"<BucketSSEConfig")
            && let Ok(fixed) = xml::marshal(&sse_config)
        {
            self.encryption_config_xml = fixed;
        }
        self.sse_config = Some(Arc::new(sse_config));
        Ok(())
    }

    // A CORS document that does not parse or validate is kept as an error: the rest of the metadata stays usable.
    fn parse_cors_config(&mut self) {
        self.cors_config = None;
        self.cors_config_err = None;
        if self.cors_config_xml.is_empty() {
            return;
        }
        let parsed = cors::parse_bucket_cors_config(self.cors_config_xml.as_slice()).and_then(|config| config.ensure_valid().map(|()| config));
        match parsed {
            Ok(config) => self.cors_config = Some(Arc::new(config)),
            Err(error) => self.cors_config_err = Some(s3lite_errkit::Shared::new(anyhow!("invalid bucket CORS configuration: {error}"))),
        }
    }

    // Whether the remote targets are stored without encryption although a key service is configured.
    pub fn targets_need_encryption(&self, app: &AppState) -> bool {
        let host = HostPorts::of(app);
        !self.bucket_targets_config_json.is_empty() && host.kms.kms().is_some() && self.bucket_targets_config_meta_json.is_empty()
    }

    pub async fn get_all_legacy_configs(&mut self, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>) -> Result<HashMap<String, Vec<u8>>> {
        let mut configs: HashMap<String, Vec<u8>> = HashMap::with_capacity(LEGACY_CONFIG_FILES.len());

        // Handle migration from lockEnabled to newer format.
        if self.lock_enabled {
            configs.insert(OBJECT_LOCK_CONFIG.to_string(), ENABLED_BUCKET_OBJECT_LOCK_CONFIG.clone());
            self.lock_enabled = false; // legacy value unset it
            // we are only interested in b.ObjectLockConfigXML or objectLockConfig value
        }

        for legacy_file in LEGACY_CONFIG_FILES {
            let config_file = pathx::join(&[BUCKET_META_PREFIX, &self.name, legacy_file]);
            match read_config_with_metadata(ctx, object_api, &config_file, ObjectOptions::default()).await {
                Ok((config_data, info)) => {
                    configs.insert(legacy_file.to_string(), config_data);
                    self.created = info.mod_time;
                }
                // in FS mode it possible that we have actual files in this folder;
                // a legacy file that is not found: proceed to look for new metadata.
                Err(error) if s3lite_errkit::find::<_, ObjectExistsAsDirectory>(&error).is_some() || s3lite_errkit::has(&error, &ConfigError::NotFound) => {}
                Err(error) => return Err(error),
            }
        }

        Ok(configs)
    }

    pub fn apply_legacy_configs(&mut self, configs: &HashMap<String, Vec<u8>>) {
        for (legacy_file, config_data) in configs {
            match legacy_file.as_str() {
                LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE if String::from_utf8_lossy(config_data) == LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG => {
                    self.object_lock_config_xml = ENABLED_BUCKET_OBJECT_LOCK_CONFIG.clone();
                    self.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.clone();
                    self.lock_enabled = false; // legacy value unset it
                    // we are only interested in b.ObjectLockConfigXML
                }
                BUCKET_POLICY_CONFIG => self.policy_config_json = config_data.clone(),
                BUCKET_NOTIFICATION_CONFIG => self.notification_config_xml = config_data.clone(),
                BUCKET_LIFECYCLE_CONFIG => self.lifecycle_config_xml = config_data.clone(),
                BUCKET_SSE_CONFIG => self.encryption_config_xml = config_data.clone(),
                BUCKET_TAGGING_CONFIG => self.tagging_config_xml = config_data.clone(),
                OBJECT_LOCK_CONFIG => {
                    self.object_lock_config_xml = config_data.clone();
                    self.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.clone();
                }
                BUCKET_QUOTA_CONFIG_FILE => self.quota_config_json = config_data.clone(),
                BUCKET_REPLICATION_CONFIG => self.replication_config_xml = config_data.clone(),
                BUCKET_TARGETS_FILE => self.bucket_targets_config_json = config_data.clone(),
                _ => {}
            }
        }
        self.default_timestamps();
    }

    pub async fn convert_legacy_configs(&mut self, config: HostPorts<'_>, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, configs: &HashMap<String, Vec<u8>>) -> Result<()> {
        self.apply_legacy_configs(configs);

        self.save(config, ctx, object_api).await?;

        for legacy_file in configs.keys() {
            let config_file = pathx::join(&[BUCKET_META_PREFIX, &self.name, legacy_file]);
            if let Err(error) = delete_config(ctx, object_api, &config_file).await
                && !s3lite_errkit::has(&error, &ConfigError::NotFound)
            {
                internal_log_if(ctx, error, &[logger::WARNING_KIND]);
            }
        }

        Ok(())
    }

    // default timestamps to metadata Created timestamp if unset.
    pub fn default_timestamps(&mut self) {
        let created = self.created;
        let updated_at_times = [
            &mut self.policy_config_updated_at,
            &mut self.encryption_config_updated_at,
            &mut self.tagging_config_updated_at,
            &mut self.object_lock_config_updated_at,
            &mut self.quota_config_updated_at,
            &mut self.replication_config_updated_at,
            &mut self.versioning_config_updated_at,
            &mut self.lifecycle_config_updated_at,
            &mut self.notification_config_updated_at,
            &mut self.bucket_targets_config_updated_at,
            &mut self.bucket_targets_config_meta_updated_at,
        ];
        for updated_at in updated_at_times {
            if updated_at.is_zero() {
                *updated_at = created;
            }
        }
    }

    // Save config to supplied ObjectLayer api.
    pub async fn save(&mut self, config: HostPorts<'_>, ctx: &Ctx, api: &Arc<dyn ObjectLayer>) -> Result<()> {
        self.parse_all_configs(config).await?;
        if let Some(error) = &self.cors_config_err {
            return Err(error.error());
        }

        // Initialize the header.
        let mut header: Vec<u8> = Vec::with_capacity(self.msgsize() + 4);
        header.extend_from_slice(&BUCKET_METADATA_FORMAT.to_le_bytes());
        header.extend_from_slice(&BUCKET_METADATA_VERSION.to_le_bytes());

        // Marshal the bucket metadata
        let data = self.encode_msg(header);

        let config_file = pathx::join(&[BUCKET_META_PREFIX, &self.name, BUCKET_METADATA_FILE]);
        save_config(ctx, api, &config_file, &data).await
    }

    // migrate config for remote targets by encrypting data if currently unencrypted and kms is configured.
    pub async fn migrate_target_config(&mut self, app: &AppState, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        // early return if no targets or already encrypted
        if !self.targets_need_encryption(app) {
            return Ok(());
        }

        let kms_context = bucket_targets_kms_context(&self.name);
        let (encrypted, encrypted_meta) = encrypt_bucket_metadata(HostPorts::of(app), HostPorts::of(app), &self.name, &self.bucket_targets_config_json, kms_context).await?;

        self.bucket_targets_config_json = encrypted;
        self.bucket_targets_config_meta_json = encrypted_meta;
        self.save(HostPorts::of(app), ctx, object_api).await
    }
}

pub static ENABLED_BUCKET_OBJECT_LOCK_CONFIG: LazyLock<Vec<u8>> = LazyLock::new(|| br#"<ObjectLockConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"#.to_vec());

pub const LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG: &str = r#"{"x-amz-bucket-object-lock-enabled":true}"#;

// The files the configurations of a bucket lived in before they moved into the bucket metadata file.
const LEGACY_CONFIG_FILES: [&str; 10] = [
    LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE,
    BUCKET_POLICY_CONFIG,
    BUCKET_NOTIFICATION_CONFIG,
    BUCKET_LIFECYCLE_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE,
    BUCKET_SSE_CONFIG,
    BUCKET_TAGGING_CONFIG,
    BUCKET_REPLICATION_CONFIG,
    BUCKET_TARGETS_FILE,
    OBJECT_LOCK_CONFIG,
];

// The context the remote targets of a bucket are encrypted with.
pub fn bucket_targets_kms_context(bucket: &str) -> kms::Context {
    kms::Context::from([(bucket.to_string(), bucket.to_string()), (BUCKET_TARGETS_FILE.to_string(), BUCKET_TARGETS_FILE.to_string())])
}

// Reuse the persistence rule before comparison, so an accepted Versioning
// event and the document Save actually writes have the same comparison key.
pub fn effective_bucket_versioning(data: &[u8], lock_enabled: bool) -> Vec<u8> {
    let keeps_versioning = |config: versioning::Versioning| config.enabled() && !config.prefixes_excluded();
    if lock_enabled && !versioning::parse_config(&mut std::io::Cursor::new(data)).is_ok_and(keeps_versioning) {
        return ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
    }
    data.to_vec()
}

// encrypt bucket metadata if kms is configured.
pub async fn encrypt_bucket_metadata(cfg: HostPorts<'_>, rt: HostPorts<'_>, bucket: &str, input: &[u8], kms_context: kms::Context) -> Result<(Vec<u8>, Vec<u8>)> {
    let Some(kms_service) = cfg.kms.kms() else {
        return Ok((input.to_vec(), Vec::new()));
    };

    let metadata: HashMap<String, String> = HashMap::new();
    let mut generate_request = kms::GenerateKeyRequest { associated_data: kms_context, ..Default::default() };
    let key = kms_service.generate_key(&mut generate_request).await?;

    let mut outbuf: Vec<u8> = Vec::new();
    let object_key = crypto::generate_key(&key.plaintext, None);
    let sealed_key = object_key.seal(&key.plaintext, crypto::generate_iv(None), &crypto::S3.string(), crypto::ObjectPath { bucket, object: "" });
    let mut metadata = crypto::S3.create_metadata(Some(metadata), &key.key_id, &key.ciphertext, &sealed_key);
    // persisted in the bucket metadata outside xl.meta: stored with the configured prefix of internal keys
    rekey_metadata(&mut metadata, rt.node.meta_prefix());
    sio::encrypt(&mut outbuf, &mut std::io::Cursor::new(input), sio::Config { key: object_key.0.to_vec(), min_version: sio::VERSION20, ..Default::default() })?;
    let metabytes = gojson::to_vec(&metadata)?;
    Ok((outbuf, metabytes))
}

// parseBucketQuota parses BucketQuota from json
// TODO(port): Go returns (quotaCfg, err) with both populated; Rust returns Result<BucketQuota>.
pub fn parse_bucket_quota(_bucket: &str, data: &[u8]) -> Result<admin_types::BucketQuota> {
    let quota_cfg: admin_types::BucketQuota = serde_json::from_slice(data)?;
    if !quota_cfg.is_valid() {
        if quota_cfg.type_ == "fifo" {
            internal_log_if(&GLOBAL_CONTEXT, anyhow!("Detected older 'fifo' quota config, 'fifo' feature is removed and not supported anymore. Please clear your quota configs using 'mc quota clear alias/bucket' and use 'mc ilm add' for expiration of objects"), &[logger::WARNING_KIND]);
            return Err(anyhow!("invalid quota type 'fifo'"));
        }
        return Err(anyhow!("Invalid quota config {quota_cfg:#?}"));
    }
    Ok(quota_cfg)
}

// The parsed form of a configuration document; None when the document is absent.
fn parse_present<T>(document: &[u8], parse: impl FnOnce(&[u8]) -> Result<T>) -> Result<Option<Arc<T>>> {
    if document.is_empty() {
        return Ok(None);
    }
    Ok(Some(Arc::new(parse(document)?)))
}

pub const LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE: &str = "object-lock-enabled.json";

pub fn bucket_metadata_lock_held(ctx: &Ctx, bucket: &str) -> bool {
    let locked_bucket = ctx.value::<BucketMetadataLockedBucket>().map_or_default(|locked| locked.0);
    locked_bucket == bucket
}

pub async fn lock_bucket_metadata_with_timeout(buckets: &BucketsState, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, bucket: &str, timeout: &DynamicTimeout) -> Result<(Ctx, Box<dyn FnOnce() + Send>)> {
    let lock = object_api.new_ns_lock(object_api.sys_dirs().meta(), &[&path_join(&[BUCKET_META_PREFIX, bucket, "metadata.lock"])]);
    if let Some(hook) = buckets.lock_bucket_metadata_acquire_hook.load_full() {
        (*hook)(bucket);
    }
    let lkctx = lock.get_lock(ctx, timeout).await?;
    let ctx = lkctx.context().with_value(BucketMetadataLockedBucket(bucket.to_string()));
    Ok((ctx, Box::new(move || lock.unlock_exclusive(lkctx))))
}

/// Context value: the bucket whose metadata lock the context holds.
#[derive(Clone, Debug)]
pub struct BucketMetadataLockedBucket(pub String);

// applyBucketConfig runs under metadata.lock, on freshly loaded metadata. It
// changes only the selected field; the caller persists once after all checks.
pub fn apply_bucket_config(metadata: &mut BucketMetadata, file: &str, data: impl AsRef<[u8]>, at: Timestamp) -> Result<bool> {
    let data: Vec<u8> = data.as_ref().to_vec();
    if bucket_config_update_only(file) && data.is_empty() {
        return Ok(false);
    }
    let name = metadata.name.clone();
    let created = metadata.created;
    let config = BucketConfigFile { bucket: &name, file, lock_enabled: !metadata.object_lock_config_xml.is_empty() };
    let incoming = new_bucket_config_state(config, data, at, created)?;
    if !incoming.candidate() {
        return Ok(false);
    }
    let (current, current_at) = replicated_bucket_config(metadata, file);
    let current = current.unwrap();
    let current_at = current_at.unwrap();
    let local = new_bucket_config_state(config, current.clone(), *current_at, created)?;
    if compare_bucket_config_states(&incoming, &local) <= 0 {
        return Ok(false);
    }
    *current = incoming.data.clone();
    *current_at = incoming.at;
    Ok(true)
}

pub fn bucket_config_update_only(file: &str) -> bool {
    file == BUCKET_VERSIONING_CONFIG || file == OBJECT_LOCK_CONFIG
}

pub async fn ensure_bucket_metadata_created(ctx: &Ctx, object: &dyn ObjectLayer, metadata: &mut BucketMetadata) -> Result<()> {
    if !metadata.created.is_zero() {
        return Ok(());
    }
    let info = object.get_bucket_info(ctx, &metadata.name, BucketOptions { no_metadata: true, ..Default::default() }).await?;
    if info.created.is_zero() {
        return Err(anyhow!("bucket metadata creation time is unknown"));
    }
    metadata.created = info.created;
    Ok(())
}

// Callers that only need to know whether a file is under the contract must not
// probe replicatedBucketConfig with a throwaway BucketMetadata.
pub fn is_replicated_bucket_config(file: &str) -> bool {
    REPLICATED_BUCKET_CONFIGS.contains(&file)
}

// TODO(port): Go returns (b, err) with both populated; Rust returns Result<BucketMetadata> (b dropped on error).
pub async fn load_bucket_metadata_parse(app: &AppState, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, bucket: &str, parse: bool) -> Result<BucketMetadata> {
    BucketMetadataLoad { app, ctx, object_api, bucket, parse }.run().await
}

/// One configuration file of a bucket, and whether the bucket has object lock (it decides how versioning is normalized).
#[derive(Debug, Clone, Copy)]
pub struct BucketConfigFile<'file> {
    pub bucket: &'file str,
    pub file: &'file str,
    pub lock_enabled: bool,
}

/// One load of the metadata of a bucket. It migrates the legacy configuration files and the unencrypted remote targets it meets.
struct BucketMetadataLoad<'load> {
    app: &'load AppState,
    ctx: &'load Ctx,
    object_api: &'load Arc<dyn ObjectLayer>,
    bucket: &'load str,
    parse: bool,
}

impl BucketMetadataLoad<'_> {
    async fn run(&self) -> Result<BucketMetadata> {
        let (mut metadata, error) = read_bucket_metadata(self.ctx, self.object_api, self.bucket).await;
        metadata.name = self.bucket.to_string(); // in-case parsing failed for some reason, make sure bucket name is not empty.
        match error {
            Some(error) if !s3lite_errkit::has(&error, &ConfigError::NotFound) => return Err(error),
            Some(_) => {}
            None => metadata.default_timestamps(),
        }

        // If bucket metadata is missing look for legacy files,
        // since we only ever had b.Created as non-zero when
        // migration was complete in 2020-May release. So this
        // a check to avoid migrating for buckets that already
        // have this field set.
        if metadata.created.is_zero()
            && let Some(migrated) = self.migrate_legacy_configs(&mut metadata).await?
        {
            return Ok(migrated);
        }

        if self.parse {
            // nothing to update, parse and proceed.
            metadata.parse_all_configs(HostPorts::of(self.app)).await?;
        }
        if metadata.cors_config_err.is_some() {
            // Keep the rest of the bucket metadata available so an operator can
            // replace or delete a CORS document accepted by an older, more lenient
            // build. Defer unrelated metadata migration until CORS is repaired.
            return Ok(metadata);
        }

        // migrate unencrypted remote targets
        if metadata.targets_need_encryption(self.app) && !bucket_metadata_lock_held(self.ctx, self.bucket) {
            let note = format!("unable to persist encrypted bucket target metadata for {}, using the existing configuration in memory", self.bucket);
            return Ok(self.reload_under_lock(note).await?.unwrap_or(metadata));
        }
        metadata.migrate_target_config(self.app, self.ctx, self.object_api).await?;
        Ok(metadata)
    }

    // Brings the legacy configuration files into the metadata. The metadata of the load that migrated them under
    // the lock is returned when this load did not hold the lock itself.
    async fn migrate_legacy_configs(&self, metadata: &mut BucketMetadata) -> Result<Option<BucketMetadata>> {
        let configs = metadata.get_all_legacy_configs(self.ctx, self.object_api).await?;
        if configs.is_empty() {
            return Ok(None);
        }
        if bucket_metadata_lock_held(self.ctx, self.bucket) {
            metadata.convert_legacy_configs(HostPorts::of(self.app), self.ctx, self.object_api, &configs).await?;
            return Ok(None);
        }
        let note = format!("unable to persist bucket metadata migration for {}, using the legacy configuration in memory", self.bucket);
        let migrated = self.reload_under_lock(note).await?;
        if migrated.is_none() {
            metadata.apply_legacy_configs(&configs);
        }
        Ok(migrated)
    }

    // Loads the metadata again while holding the metadata lock, which persists what the load migrates.
    // None when the lock is unavailable: that is logged with the note and the caller goes on with what it has.
    async fn reload_under_lock(&self, unavailable_note: String) -> Result<Option<BucketMetadata>> {
        match self.load_under_lock().await {
            Ok(migrated) => Ok(Some(migrated)),
            Err(error) if s3lite_errkit::has(&error, &BucketMetadataError::BucketMetadataMigrationLockUnavailable) => {
                internal_log_once_if(self.ctx, anyhow!("{unavailable_note}: {error}"), &("bucket-metadata-migration-lock-".to_string() + self.bucket), &[]);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    async fn load_under_lock(&self) -> Result<BucketMetadata> {
        let timeout = &self.app.buckets.bucket_metadata_migration_timeout;
        let (ctx, unlock) = lock_bucket_metadata_with_timeout(&self.app.buckets, self.ctx, self.object_api, self.bucket, timeout)
            .await
            // The caller tells this failure by its type (`reload_under_lock`): any failure of the lock is the same one.
            .map_err(|_| Error::from(BucketMetadataError::BucketMetadataMigrationLockUnavailable))?;
        let _unlock = scopeguard::guard(unlock, |release| release());
        self.object_api.get_bucket_info(&ctx, self.bucket, BucketOptions { no_metadata: true, ..Default::default() }).await?;
        Box::pin(load_bucket_metadata_parse(self.app, &ctx, self.object_api, self.bucket, self.parse)).await
    }
}

// Only these fields share the site-replication source-time ordering contract.
// Bulk apply/import process Object Lock before Versioning, whose effective
// document depends on it. Periodic heal retains its existing type order.
pub static REPLICATED_BUCKET_CONFIGS: [&str; 6] = [
    OBJECT_LOCK_CONFIG, BUCKET_VERSIONING_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_TAGGING_CONFIG, BUCKET_SSE_CONFIG, BUCKET_QUOTA_CONFIG_FILE,
];

pub fn compare_bucket_config_states(left: &BucketConfigState, right: &BucketConfigState) -> i32 {
    left.ordering(right) as i32
}

pub fn new_bucket_config_state(config: BucketConfigFile<'_>, data: Vec<u8>, at: Timestamp, created: Timestamp) -> Result<BucketConfigState> {
    let (data, key) = bucket_config_payload(config.bucket, config.file, data, config.lock_enabled)?;
    let at = if at.is_zero() { created } else { at };
    let valid = !created.is_zero() && !at.is_before(created);
    let real = valid && at.is_after(created) && !(bucket_config_update_only(config.file) && data.is_empty());
    Ok(BucketConfigState { data, key, at, real, valid })
}

#[derive(Debug, Clone, Default)]
pub struct BucketConfigState {
    pub data: Vec<u8>,
    pub key: Vec<u8>,
    pub at: Timestamp,
    pub real: bool,
    pub valid: bool,
}

impl BucketConfigState {
    pub fn candidate(&self) -> bool {
        self.valid && (self.real || !self.data.is_empty())
    }

    // The order of two states of one file: a valid state beats an invalid one, a real change beats a baseline,
    // later source time beats earlier, and at equal source time a real deletion wins (it prevents resurrection).
    pub fn ordering(&self, other: &Self) -> std::cmp::Ordering {
        self.valid.cmp(&other.valid)
            .then(self.real.cmp(&other.real))
            .then_with(|| if self.real { self.at.cmp(&other.at).then(self.data.is_empty().cmp(&other.data.is_empty())) } else { std::cmp::Ordering::Equal })
            .then_with(|| self.key.cmp(&other.key))
    }
}

// Validate with the same parsers as Save. Policy's established empty-policy
// semantics are deletion; a parsed zero quota is still a live document.
pub fn bucket_config_payload(bucket: &str, file: &str, data: Vec<u8>, lock_enabled: bool) -> Result<(Vec<u8>, Vec<u8>)> {
    if data.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    match file {
        BUCKET_POLICY_CONFIG => policy_payload(bucket, data),
        BUCKET_QUOTA_CONFIG_FILE => {
            let key = gojson::to_vec(&parse_bucket_quota(bucket, &data)?)?;
            Ok((data, key))
        }
        BUCKET_TAGGING_CONFIG => {
            tags::parse_bucket_xml(&mut std::io::Cursor::new(&data))?;
            Ok(keyed_by_data(data))
        }
        BUCKET_SSE_CONFIG => {
            bucketsse::parse_bucket_sse_config(&mut std::io::Cursor::new(&data))?;
            Ok(keyed_by_data(data))
        }
        OBJECT_LOCK_CONFIG => {
            objectlock::parse_object_lock_config(&mut std::io::Cursor::new(&data))?;
            Ok(keyed_by_data(data))
        }
        BUCKET_VERSIONING_CONFIG => {
            let data = effective_bucket_versioning(&data, lock_enabled);
            versioning::parse_config(&mut std::io::Cursor::new(&data))?;
            Ok(keyed_by_data(data))
        }
        _ => Ok(keyed_by_data(data)),
    }
}

// A document with itself as its comparison key.
pub fn keyed_by_data(data: Vec<u8>) -> (Vec<u8>, Vec<u8>) {
    (data.clone(), data)
}

// Policy's established empty-policy semantics are deletion; replication uses explicit null as a tombstone.
// Ordinary policy PUTs validate their JSON before entering this metadata path.
pub fn policy_payload(bucket: &str, data: Vec<u8>) -> Result<(Vec<u8>, Vec<u8>)> {
    if data.trim_ascii() == b"null" {
        return Ok((Vec::new(), Vec::new()));
    }
    let config = parse_bucket_policy_strict_bytes(&data, bucket)?;
    if config.is_blank() {
        return Ok((Vec::new(), Vec::new()));
    }
    let key = canonical_policy_key(&config).unwrap_or_default();
    Ok((data, key))
}

// The canonical form of a policy; none for a blank policy.
pub fn canonical_policy_key(config: &policy::BucketPolicy) -> Option<Vec<u8>> {
    if config.is_blank() {
        return None;
    }
    let mut document = serde_json::Map::new();
    document.insert("Version".to_string(), json_of(&config.version));
    if !config.id.is_empty() {
        document.insert("ID".to_string(), json_of(&config.id));
    }
    let statements: Vec<serde_json::Value> = config.statements.iter().map(|statement| serde_json::Value::Object(canonical_statement(statement))).collect();
    document.insert("Statement".to_string(), serde_json::Value::Array(statements));
    Some(canonical_text(&serde_json::Value::Object(document)).into_bytes())
}

// The fields of one policy statement by their document names; the optional ones only when they are set.
pub fn canonical_statement(statement: &policy::BPStatement) -> serde_json::Map<String, serde_json::Value> {
    let mut fields = serde_json::Map::new();
    fields.insert("Effect".to_string(), json_of(&statement.effect));
    fields.insert("Principal".to_string(), json_of(&statement.principal));
    let optional = [
        ("Sid", statement.sid.is_empty(), json_of(&statement.sid)),
        ("Action", statement.actions.is_empty(), json_of(&statement.actions)),
        ("NotAction", statement.not_actions.is_empty(), json_of(&statement.not_actions)),
        ("Resource", statement.resources.is_empty(), json_of(&statement.resources)),
        ("NotResource", statement.not_resources.is_empty(), json_of(&statement.not_resources)),
        ("Condition", statement.conditions.is_empty(), json_of(&statement.conditions)),
    ];
    for (name, is_empty, value) in optional {
        if !is_empty {
            fields.insert(name.to_string(), value);
        }
    }
    fields
}

// The canonical text of a JSON value: object keys in order, arrays sorted by the text of their canonical elements.
pub fn canonical_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Array(elements) => {
            let mut texts: Vec<String> = elements.iter().map(canonical_text).collect();
            texts.sort();
            format!("[{}]", texts.join(","))
        }
        serde_json::Value::Object(fields) => {
            let sorted: BTreeMap<&String, &serde_json::Value> = fields.iter().collect();
            let texts: Vec<String> = sorted.iter().map(|(name, field)| format!("{}:{}", serde_json::Value::String((*name).clone()), canonical_text(field))).collect();
            format!("{{{}}}", texts.join(","))
        }
        scalar => scalar.to_string(),
    }
}

// The value of a plain data type (strings, sets, maps of strings) as JSON; such a type always serializes.
pub fn json_of<Data: Serialize>(data: &Data) -> serde_json::Value {
    serde_json::to_value(data).unwrap_or_default()
}

// enforceRetentionForDeletion checks if it is appropriate to remove an
// object according to locking configuration when this is lifecycle/ bucket quota asking.
pub fn enforce_retention_for_deletion(ctx: &Ctx, obj_info: &ObjectInfo) -> bool {
    if obj_info.delete_marker {
        return false;
    }
    if objectlock::get_object_legal_hold_meta(&obj_info.user_defined).status == *objectlock::LEGAL_HOLD_ON {
        return true;
    }
    retention_protects(ctx, &objectlock::get_object_retention_meta(&obj_info.user_defined))
}

// Whether the retention of a stored version still protects it; an unreadable clock cannot prove it expired.
pub fn retention_protects(ctx: &Ctx, retention: &objectlock::ObjectRetention) -> bool {
    if retention.mode != *objectlock::RET_COMPLIANCE && retention.mode != *objectlock::RET_GOVERNANCE {
        return false;
    }
    clock_now(ctx).is_none_or(|now| retention_active_at(retention, now))
}

// The NTP clock, or None (and a log entry) when it cannot be read: callers treat that as "cannot prove that the
// retention expired".
pub fn clock_now(ctx: &Ctx) -> Option<Timestamp> {
    match objectlock::utc_now_ntp() {
        Ok(now) => Some(now),
        Err(error) => {
            internal_log_if(ctx, error, &[logger::WARNING_KIND]);
            None
        }
    }
}

// Whether the retention of a stored version protects it from deletion or overwrite at `now`.
pub fn retention_active_at(retention: &objectlock::ObjectRetention, now: Timestamp) -> bool {
    (retention.mode == *objectlock::RET_COMPLIANCE || retention.mode == *objectlock::RET_GOVERNANCE) && retention.retain_until_date.time > Some(now)
}

pub async fn lock_bucket_metadata(app: &AppState, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, bucket: &str) -> Result<(Ctx, Box<dyn FnOnce() + Send>)> {
    lock_bucket_metadata_with_timeout(&app.buckets, ctx, object_api, bucket, &app.infra.operation_timeout).await
}

pub fn rebase_bucket_config_defaults(metadata: &mut BucketMetadata, old_created: Timestamp) {
    if metadata.created.is_equal(old_created) {
        return;
    }
    // These six fields alone use Created to distinguish a baseline from a
    // tombstone. Preserve actual source times when adopting an existing bucket.
    let created = metadata.created;
    for file in REPLICATED_BUCKET_CONFIGS.iter() {
        let (_, at) = replicated_bucket_config(metadata, file);
        let at = at.unwrap();
        if at.is_zero() || at.is_equal(old_created) {
            *at = created;
        }
    }
}

// Encode the validated policy fields explicitly: BPStatement's required
// Action/Resource tags otherwise try to marshal empty sets for the supported
// NotAction/NotResource alternatives. This stays within the existing schema.
pub fn canonical_bucket_policy(config: &policy::BucketPolicy) -> Result<Option<Vec<u8>>> {
    Ok(canonical_policy_key(config))
}
