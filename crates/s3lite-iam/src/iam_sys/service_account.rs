use crate::*;
use crate::prelude::*;
use parking_lot::Mutex as PLMutex;
use parking_lot::RwLock as PLRwLock;
use std::sync::atomic::AtomicU64;
use tokio_util::sync::CancellationToken;
use crate::internal::{auth, logger};
use s3lite_types::reloc::iam::{
    NewServiceAccountOpts, SRV_USERS_SYS_TYPE,
};
use rand::RngExt;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use chrono::Utc;
use crate::admin_types;
use std::collections::HashMap;
use std::time::Duration;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::claims::Claims;

/// Logs, for each peer that failed to apply a cluster-wide notification, the error it answered with.
pub fn log_peer_failures(ctx: &s3lite_ctx::Ctx, peers: &[NotificationPeerErr]) {
    for peer in peers {
        if let Some(error) = &peer.err {
            logger::get_req_info(ctx).set_tags("peerAddress", &peer.host.string());
            iam_log_if(ctx, Some(error), &[]);
        }
    }
}

// A random wait of up to `max_seconds`.
pub(super) fn random_interval(rng: &mut rand::rngs::StdRng, max_seconds: f64) -> Duration {
    Duration::from_secs_f64(rng.random::<f64>() * max_seconds)
}

// When the error is one the storage recovers from: logs it, sleeps a random interval and answers true (retry).
pub(super) async fn sleep_if_retriable(error: &Error, rng: &mut rand::rngs::StdRng) -> bool {
    if !config_retriable_errors(Some(error)) {
        return false;
    }
    let retry_interval = random_interval(rng, 1.0);
    logger::info("Waiting for the s3.lite IAM sub-system to be initialized.. possible cause (%v) (retrying in %s)", &[error, &format!("{retry_interval:?}")]);
    tokio::time::sleep(retry_interval).await;
    true
}

// time.Time{}
pub fn zero_time() -> Timestamp {
    use chrono::TimeZone;
    Timestamp(Utc.with_ymd_and_hms(1, 1, 1, 0, 0, 0).unwrap())
}

// Checks a new service account request; returns its marshalled session policy (empty when it inherits).
pub(super) fn validate_new_service_account(parent_user: &str, options: &NewServiceAccountOpts) -> Result<Vec<u8>> {
    if parent_user.is_empty() {
        return Err(RequestError::InvalidArgument.into());
    }

    if !options.access_key.is_empty() && options.secret_key.is_empty() {
        return Err(anyhow::Error::new(auth::CredentialError::NoSecretKeyWithAccessKey));
    }
    if !options.secret_key.is_empty() && options.access_key.is_empty() {
        return Err(anyhow::Error::new(auth::CredentialError::NoAccessKeyWithSecretKey));
    }

    let policy_buf = marshal_service_account_policy(options.session_policy.as_ref())?.unwrap_or_default();

    // found newly requested service account, to be same as
    // parentUser, reject such operations.
    if parent_user == options.access_key {
        return Err(IamError::IAMActionNotAllowed.into());
    }
    if SITE_REPLICATOR_SVC_ACC == options.access_key && !options.allow_site_replicator_account {
        return Err(IamError::IAMActionNotAllowed.into());
    }
    Ok(policy_buf)
}

// The credentials of a new service account: the requested key pair, else a generated one.
pub(super) fn new_service_account_credentials(parent_user: &str, groups: Vec<String>, options: &NewServiceAccountOpts, claims: &mut Claims) -> Result<auth::Credentials> {
    // (the validation of the request let through a key pair or none: a secret key never comes without its access key)
    let (access_key, secret_key) = if !options.access_key.is_empty() {
        (options.access_key.clone(), options.secret_key.clone())
    } else {
        auth::generate_credentials()?
    };
    let mut cred = auth::create_new_credentials_with_metadata(&access_key, &secret_key, claims, &secret_key)?;
    cred.parent_user = parent_user.to_string();
    cred.groups = groups;
    cred.status = requested_account_status(&options.status)?;
    cred.name = options.name.clone();
    cred.description = options.description.clone();
    Ok(cred)
}

// The claims of a new service account that name its parent and its policy: embedded, or inherited from the parent.
pub(super) fn service_account_policy_claims(parent_user: &str, options: &NewServiceAccountOpts, policy_buf: &[u8]) -> Claims {
    let mut claims = Claims::new();
    claims.insert(PARENT_CLAIM.to_string(), serde_json::Value::String(parent_user.to_string()));
    let (encoded_policy, policy_type) = embedded_policy_claim(options, policy_buf);
    if let Some(encoded_policy) = encoded_policy {
        claims.insert(policy::SESSION_POLICY_NAME.to_string(), serde_json::Value::String(encoded_policy));
    }
    claims.insert(iam_policy_claim_name_sa(), serde_json::Value::String(policy_type.to_string()));
    claims
}

// The base64 session policy a new service account embeds (if any) and the policy type claim that goes with it.
fn embedded_policy_claim(options: &NewServiceAccountOpts, policy_buf: &[u8]) -> (Option<String>, &'static str) {
    use base64::Engine;
    let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    if !policy_buf.is_empty() {
        return (Some(encode(policy_buf)), EMBEDDED_POLICY_TYPE);
    }
    if !options.preserve_empty_embedded_policy {
        return (None, INHERITED_POLICY_TYPE);
    }
    if let Some(session_policy) = &options.session_policy {
        let mut normalized = session_policy.clone();
        if normalized.version.is_empty() {
            normalized.version = policy::DEFAULT_VERSION.to_string();
        }
        // (a policy is a plain tree of strings: it always serializes)
        return (Some(encode(&serde_json::to_vec(&normalized).unwrap_or_default())), EMBEDDED_POLICY_TYPE);
    }
    match options.claims.get(policy::SESSION_POLICY_NAME).and_then(|value| value.as_str()) {
        Some(raw) if !raw.is_empty() => (Some(raw.to_string()), EMBEDDED_POLICY_TYPE),
        _ => (None, INHERITED_POLICY_TYPE),
    }
}

// Add all the necessary claims for the service account.
pub(super) fn add_snapshot_claims(claims: &mut Claims, options: &NewServiceAccountOpts) {
    for (name, value) in options.claims.iter() {
        // Older snapshots may carry this cache-only, decoded policy claim.
        if name.as_str() == SESSION_POLICY_NAME_EXTRACTED.as_str() {
            continue;
        }
        // An explicit policy, including an empty one, owns this claim.
        if name == policy::SESSION_POLICY_NAME && options.session_policy.is_some() {
            continue;
        }
        if !claims.contains_key(name) {
            claims.insert(name.clone(), value.clone());
        }
    }
}

// The stored status of a requested account status: enabled when none was named.
fn requested_account_status(status: &str) -> Result<String> {
    if status.is_empty() || status == auth::ACCOUNT_ON || status == admin_types::ACCOUNT_ENABLED.to_string() {
        Ok(auth::ACCOUNT_ON.to_string())
    } else if status == auth::ACCOUNT_OFF || status == admin_types::ACCOUNT_DISABLED.to_string() {
        Ok(auth::ACCOUNT_OFF.to_string())
    } else {
        Err(RequestError::InvalidArgument.into())
    }
}

// The errors of a validation pass, one per line (errors.Join).
pub(super) fn join_errors(errors: &[Error]) -> String {
    errors.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join("\n")
}

// The parent claim of a service account session token must name the parent user the backend detected.
pub(super) fn parent_claim_matches(args: &policy::Args, parent_user: &str) -> bool {
    match args.claims.get(PARENT_CLAIM) {
        // Reject malformed/malicious requests; the claim must equal the parent detected in the backend.
        Some(claim) => claim.as_str() == Some(parent_user),
        // This is needed so a malicious user cannot
        // use a leaked session key of another user
        // to widen its privileges.
        None => false,
    }
}

// NewIAMSysWith - creates the IAM system over the given contexts (a test passes its own).
pub fn new_iam_sys_with(auth: AuthCtx<'static>) -> IAMSys {
    IAMSys {
        auth,
        last_refresh_time_unix_nano: AtomicU64::new(0),
        last_refresh_duration_milliseconds: AtomicU64::new(0),
        total_refresh_successes: AtomicU64::new(0),
        total_refresh_failures: AtomicU64::new(0),
        mutex: PLMutex::new(()),
        iam_refresh_interval: PLRwLock::new(Duration::default()),
        ldap_config: PLRwLock::new(Default::default()),
        open_id_config: PLRwLock::new(Default::default()),
        ststls_config: PLRwLock::new(Default::default()),
        users_sys_type: PLRwLock::new(SRV_USERS_SYS_TYPE.to_string()),
        roles_map: PLRwLock::new(HashMap::new()),
        store: PLRwLock::new(None),
        config_loaded: CancellationToken::new(),
    }
}

// The IAM system as the process state holds it (what the composition root and the test beds install).
pub fn new_iam_handle(auth: AuthCtx<'static>) -> Arc<dyn IamHandle> {
    let iam = auth.iam;
    let sys = Arc::new(new_iam_sys_with(auth));
    iam.install_batch_policies(sys.clone());
    sys
}

// The concrete IAM system of a state (test beds and the composition root; production code goes through the traits).
pub fn iam_system(iam: &IamState) -> Arc<IAMSys> {
    let handle = iam.iam_sys.as_ref().expect("the IAM system is installed");
    handle.hub_into_any_arc().downcast::<IAMSys>().unwrap_or_else(|_| panic!("the installed IAM system is the IAMSys of this crate"))
}
