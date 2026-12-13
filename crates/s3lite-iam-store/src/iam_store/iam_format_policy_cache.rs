use crate::*;
use crate::prelude::*;
use std::any::Any;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::wire_json;
use s3lite_types::reloc::iam::{
    GroupInfo, IAM_CONFIG_PREFIX, MappedPolicy, PolicyDoc, UserIdentity,
    default_policy_doc, new_mapped_policy,
};
use s3lite_ports::cmd::iam_cache::IamCache;
use crate::pkg::policy;
use crate::ports::iam::IAMStorageAPI;
use crate::s3_client::pkg::set;
use crate::admin_types;
use crate::internal::{auth, jwt};
use crate::iam_store::constants::{CACHE_LOCK_PATIENCE, IAM_FORMAT_FILE, IAM_FORMAT_VERSION1};
use crate::iam_store::iam_format::IamFormat;
use crate::iam_store::without_absent::validate_svc_expiration_in_utc;
use crate::iam_store::name_predicate::NamePredicate;
use crate::iam_store::name_decoder::NameDecoder;

#[cfg(test)]
#[path = "cache_lock_tests.rs"]
mod cache_lock_tests;

pub fn new_iam_format_version1() -> IamFormat {
    IamFormat { version: IAM_FORMAT_VERSION1 }
}

pub fn get_iam_format_file_path() -> String {
    IAM_CONFIG_PREFIX.to_string() + SLASH_SEPARATOR + IAM_FORMAT_FILE
}

pub async fn save_iam_format(auth: &AuthCtx<'_>, ctx: &Ctx, store: &dyn IAMStorageAPI) -> Result<()> {
    bootstrap_trace_msg(auth, "Load IAM format file");
    let mut iam_fmt = IamFormat::default();
    let path = get_iam_format_file_path();
    if let Err(error) = store.load_iam_config(ctx, &mut iam_fmt, &path).await
        && !s3lite_errkit::has(&error, &ConfigError::NotFound) {
            // if IAM format
            return Err(error);
        }

    if iam_fmt.version >= IAM_FORMAT_VERSION1 {
        // Nothing to do.
        return Ok(());
    }

    bootstrap_trace_msg(auth, "Write IAM format file");
    // Save iam format to version 1.
    store.save_iam_config(ctx, &new_iam_format_version1(), &path, vec![]).await
}

/// The store ports take a dynamically typed record (`&dyn Any`); these two functions are the closed list of the
/// persisted IAM record types and encode/decode them with the reference's JSON conventions (the files are shared with
/// the reference servers). marshalIamAny encodes a persisted IAM record (the types the stores save).
pub fn marshal_iam_any(item: &(dyn Any + Send + Sync)) -> Result<Vec<u8>> {
    macro_rules! enc {
        ($($t:ty),+) => { $( if let Some(record) = item.downcast_ref::<$t>() { return Ok(wire_json::to_vec(record)?); } )+ };
    }
    enc!(UserIdentity, GroupInfo, MappedPolicy, PolicyDoc, IamFormat, IamRevision, serde_json::Value, String, Vec<u8>,
        HashMap<String, String>, HashMap<String, serde_json::Value>);
    Err(anyhow!("unsupported IAM record type"))
}

/// How a record is rewritten for a volume the original server reads too.
pub(crate) type SharedForm = fn(&str, &(dyn Any + Send + Sync), Vec<u8>) -> serde_json::Result<Vec<u8>>;

/// The bytes of the record to store at `path`, in the shared form when there is one to take. A form that cannot be
/// written fails the save: the record is not stored in another one.
pub(crate) fn record_bytes(path: &str, item: &(dyn Any + Send + Sync), shared_form: Option<SharedForm>) -> Result<Vec<u8>> {
    let data = marshal_iam_any(item)?;
    match shared_form {
        Some(form) => Ok(form(path, item, data)?),
        None => Ok(data),
    }
}

/// unmarshalIamAny decodes a persisted IAM record into `item` (the types the stores load).
pub fn unmarshal_iam_any(data: &[u8], item: &mut (dyn Any + Send + Sync)) -> Result<()> {
    macro_rules! dec {
        ($($t:ty),+) => { $( if let Some(record) = item.downcast_mut::<$t>() { *record = serde_json::from_slice(data)?; return Ok(()); } )+ };
    }
    dec!(UserIdentity, GroupInfo, MappedPolicy, PolicyDoc, IamFormat, IamRevision, serde_json::Value, String, Vec<u8>,
        HashMap<String, String>, HashMap<String, serde_json::Value>);
    Err(anyhow!("unsupported IAM record type"))
}

// Set default canned policies only if not already overridden by users.
pub fn set_default_canned_policies(policies: &mut HashMap<String, PolicyDoc>) {
    for default_policy in policy::DEFAULT_POLICIES.iter() {
        if !policies.contains_key(&default_policy.name) {
            policies.insert(default_policy.name.clone(), default_policy_doc(default_policy.definition.clone()));
        }
    }
}

// Remove a stored policy from cache. A built-in policy's deletion removes its
// override, so its native definition remains available with native metadata.
// The durable tombstone is retained separately to reject stale overrides.
pub fn remove_policy_from_cache(name: &str, policies: &mut HashMap<String, PolicyDoc>) -> bool {
    policies.remove(name);
    let Some(default_policy) = policy::DEFAULT_POLICIES.iter().find(|default_policy| default_policy.name == name) else {
        return false;
    };
    policies.insert(name.to_string(), default_policy_doc(default_policy.definition.clone()));
    true
}

/// onMultiThreadRuntime reports whether the caller runs inside a multi-thread tokio runtime (where a thread that has to
/// wait for a lock must say so with `block_in_place`, which hands its scheduler slot to another thread).
fn on_multi_thread_runtime() -> bool {
    matches!(tokio::runtime::Handle::try_current().map(|handle| handle.runtime_flavor()), Ok(tokio::runtime::RuntimeFlavor::MultiThread))
}

/// readCache takes the cache read lock. A wait longer than `cacheLockPatience` (a holder suspended across an await)
/// runs under `block_in_place`, so waiting authentications can never occupy every worker the holder needs to resume.
pub(super) fn read_cache(lock: &parking_lot::RwLock<IamCache>) -> parking_lot::RwLockReadGuard<'_, IamCache> {
    if let Some(guard) = lock.try_read_for(CACHE_LOCK_PATIENCE) {
        return guard;
    }
    if on_multi_thread_runtime() {
        return tokio::task::block_in_place(|| lock.read());
    }
    lock.read()
}

/// writeCache is `readCache` for the cache write lock.
pub(super) fn write_cache(lock: &parking_lot::RwLock<IamCache>) -> parking_lot::RwLockWriteGuard<'_, IamCache> {
    if let Some(guard) = lock.try_write_for(CACHE_LOCK_PATIENCE) {
        return guard;
    }
    if on_multi_thread_runtime() {
        return tokio::task::block_in_place(|| lock.write());
    }
    lock.write()
}

// The policy docs whose policy matches the bucket (all of them for an empty bucket name).
pub(super) fn policy_docs_matching_bucket(policy_docs: &HashMap<String, PolicyDoc>, bucket_name: &str) -> HashMap<String, PolicyDoc> {
    policy_docs
        .iter()
        .filter(|(_, policy_doc)| bucket_name.is_empty() || policy_doc.policy.match_resource(bucket_name))
        .map(|(name, policy_doc)| (name.clone(), policy_doc.clone()))
        .collect()
}

// helper function - does not take locks.
pub fn filter_policies(cache: &IamCache, policy_name: &str, bucket_name: &str) -> (String, policy::Policy) {
    let mut policies: Vec<String> = Vec::new();
    let mut to_merge: Vec<policy::Policy> = Vec::new();
    for policy in new_mapped_policy(policy_name).to_slice() {
        let Some(policy_doc) = cache.iam_policy_docs_map.get(&policy) else {
            continue;
        };
        if bucket_name.is_empty() || policy_doc.policy.match_resource(bucket_name) {
            to_merge.push(policy_doc.policy.clone());
            policies.push(policy);
        }
    }
    (policies.join(","), policy::merge_all_policies(to_merge))
}

// Whether the account may sign in.
pub(super) fn account_status(credentials: &s3lite_auth::auth::Credentials) -> admin_types::AccountStatus {
    if credentials.is_valid() {
        return admin_types::ACCOUNT_ENABLED;
    }
    admin_types::ACCOUNT_DISABLED
}

// A name passes when there is no predicate, or the predicate accepts it.
pub fn passes(predicate: NamePredicate<'_>, name: &str) -> bool {
    predicate.is_none_or(|accept| accept(name))
}

// The name as the caller wants to see it.
pub fn decoded_name(decode_func: NameDecoder<'_>, name: &str) -> String {
    decode_func.map_or_else(|| name.to_string(), |decode| decode(name))
}

pub(super) fn sorted_policies(mapped_policy: &MappedPolicy) -> Vec<String> {
    let mut policies = mapped_policy.to_slice();
    policies.sort();
    policies
}

// The value of a claim, when the token carries it.
pub(super) fn claim_value(claims: &jwt::MapClaims, name: &str) -> Option<String> {
    let (value, found) = claims.lookup(name);
    found.then_some(value)
}

pub(super) fn sorted_names(names: &set::StringSet) -> Vec<String> {
    let mut sorted = names.to_slice();
    sorted.sort();
    sorted
}

// updatedServiceAccountCredentials returns credentials, the stored credential of
// service account accessKey, with the edits of opts and a session token
// signed again for them.
pub fn updated_service_account_credentials(auth: &AuthCtx, ctx: &Ctx, access_key: &str, credentials: auth::Credentials, options: &UpdateServiceAccountOpts) -> Result<auth::Credentials> {
    let mut credentials = credentials;
    let current_secret_key = credentials.secret_key.clone();
    apply_credential_edits(ctx, &mut credentials, options)?;

    let mut claims = get_claims_from_token_with_secret_with(auth, &credentials.session_token, &current_secret_key)
        .map_err(|error| anyhow!("unable to get svc acc claims: {error}"))?;

    // Extracted session policy name string can be removed as its not useful
    // at this point.
    claims.delete(&SESSION_POLICY_NAME_EXTRACTED);

    apply_session_policy_edit(&mut claims, options)?;

    credentials.session_token = auth::jwt_sign_with_access_key(access_key, &mut claims.map(), &credentials.secret_key);
    // The stored claims are those of the new token; the save extracts them.
    credentials.claims = Default::default();
    Ok(credentials)
}

// The secret key, name, description, expiration and status edits of the request.
fn apply_credential_edits(ctx: &Ctx, credentials: &mut auth::Credentials, options: &UpdateServiceAccountOpts) -> Result<()> {
    if !options.secret_key.is_empty() {
        if !auth::is_secret_key_valid(&options.secret_key) {
            return Err(anyhow::Error::new(auth::CredentialError::InvalidSecretKeyLength));
        }
        credentials.secret_key = options.secret_key.clone();
    }

    if !options.name.is_empty() {
        credentials.name = options.name.clone();
    }

    if !options.description.is_empty() {
        credentials.description = options.description.clone();
    }

    if let Some(expiration) = &options.expiration {
        let expiration_in_utc = *expiration;
        validate_svc_expiration_in_utc(ctx, expiration_in_utc.clone())?;
        credentials.expiration = expiration_in_utc;
    }

    // The caller did not ask to update status account, do nothing
    if options.status.is_empty() {
        return Ok(());
    }
    // Update account status
    if options.status == admin_types::ACCOUNT_ENABLED.to_string() {
        credentials.status = auth::ACCOUNT_ON.to_string();
    } else if options.status == admin_types::ACCOUNT_DISABLED.to_string() {
        credentials.status = auth::ACCOUNT_OFF.to_string();
    } else if options.status == auth::ACCOUNT_ON || options.status == auth::ACCOUNT_OFF {
        credentials.status = options.status.clone();
    } else {
        return Err(anyhow::Error::msg("unknown account status value"));
    }
    Ok(())
}

// A nil sessionPolicy is an edit that does not concern the policy, and
// the embedded one stays. Only a policy that was given, and is empty,
// removes it: the account then has all its parent is allowed, which is
// usually more.
fn apply_session_policy_edit(claims: &mut jwt::MapClaims, options: &UpdateServiceAccountOpts) -> Result<()> {
    if options.session_policy.is_none() {
        return Ok(());
    }
    let policy_buf = marshal_service_account_policy(options.session_policy.as_ref())?.unwrap_or_default();
    if policy_buf.is_empty() {
        claims.delete(policy::SESSION_POLICY_NAME);
        claims.set(&iam_policy_claim_name_sa(), INHERITED_POLICY_TYPE.into());
    } else {
        // Overwrite session policy claims.
        use base64::Engine as _;
        let encoded_policy = base64::engine::general_purpose::STANDARD.encode(&policy_buf);
        claims.set(policy::SESSION_POLICY_NAME, encoded_policy.into());
        claims.set(&iam_policy_claim_name_sa(), EMBEDDED_POLICY_TYPE.into());
    }
    Ok(())
}
