use crate::cmd::*;
use crate::prelude::*;
use crate::pkg::ldap as xldap;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, ZipBuf, parent_or_self};
use crate::admin_types;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use crate::internal::{auth, logger};
use s3lite_ctx::Ctx;
use crate::internal::config::dns;

/// The options to create the imported service account with.
pub(super) fn imported_service_account_opts(user: &str, svc_acct_req: &admin_types::SRSvcAccCreate, session_policy: Option<policy::Policy>) -> NewServiceAccountOpts {
    let svc_acct_claims: serde_json::Map<String, serde_json::Value> = svc_acct_req.claims.clone().into_iter().collect();
    NewServiceAccountOpts {
        access_key: user.to_string(),
        secret_key: svc_acct_req.secret_key.clone(),
        status: svc_acct_req.status.clone(),
        session_policy,
        preserve_empty_embedded_policy: svc_acct_claims_have_embedded_policy(&svc_acct_claims),
        claims: svc_acct_claims,
        name: svc_acct_req.name.clone(),
        description: svc_acct_req.description.clone(),
        expiration: svc_acct_req.expiration.clone(),
        allow_site_replicator_account: false,
        ..Default::default()
    }
}

pub fn add_expiration_to_cond_values(exp: &Option<Timestamp>, cond_values: &mut HashMap<String, Vec<String>>) -> Result<()> {
    let Some(expiry) = exp.filter(|expiry| !expiry.is_zero() && *expiry != *TIME_SENTINEL) else {
        return Ok(());
    };
    let dur = expiry.signed_duration_since(*Timestamp::now());
    if dur <= chrono::Duration::zero() {
        return Err(anyhow!("unsupported expiration time"));
    }
    cond_values.insert("DurationSeconds".to_string(), vec![dur.num_seconds().to_string()]);
    Ok(())
}

// hasActiveSessionPolicy follows the same credential dispatch as the IAM system.IsAllowed.
// Expiring service accounts also satisfy IsTemp and are evaluated as STS there.
// Callers use this only after authorization under built-in IAM.
pub(crate) fn has_active_session_policy(cred: &auth::Credentials) -> bool {
    let args = policy::Args {
        claims: cred.claims.clone(),
        ..Default::default()
    };
    if cred.is_temp() {
        let (has_sp, _) = is_allowed_by_session_policy(&args);
        return has_sp;
    }
    if cred.is_service_account() {
        if cred.claims.get(&iam_policy_claim_name_sa()) == Some(&serde_json::Value::from(INHERITED_POLICY_TYPE)) {
            return false;
        }
        let (has_sp, _) = is_allowed_by_session_policy_for_service_account(&args);
        return has_sp;
    }
    false
}

// canManageRootCredentials is an additional guard after built-in IAM authorization.
// The signature's owner flag is insufficient: historical empty session policies
// clear it even though the service account still inherits root's permissions.
pub(crate) fn can_manage_root_credentials(iam: &IamState, cred: &auth::Credentials) -> bool {
    cred.access_key == iam.active_cred.read().access_key
        || (cred.parent_user == iam.active_cred.read().access_key && cred.access_key != SITE_REPLICATOR_SVC_ACC && !has_active_session_policy(cred))
}

// isAllowedServiceAccountAction preserves regular users' self inspection and
// cleanup even without a policy attachment, while enforcing explicit denies.
// Derived credentials and external authorization plugins use full IAM evaluation.
pub(crate) async fn is_allowed_service_account_action(iam: &IamState, cred: &auth::Credentials, args: policy::Args) -> bool {
    if args.deny_only && !args.is_owner && !cred.is_temp() && !cred.is_service_account() && iam.authz_plugin().is_none() {
        return match policy_of_user(iam, &args.account_name, &args.groups).await {
            Ok(combined_policy) => combined_policy.is_allowed(&args),
            Err(error) => {
                iam_log_if(&GLOBAL_CONTEXT, &error, &[]);
                false
            }
        };
    }
    iam.iam_sys.is_allowed(args).await
}

/// The policies attached to a user and its groups, combined.
async fn policy_of_user(iam: &IamState, name: &str, groups: &[String]) -> Result<policy::Policy> {
    let policies = iam.iam_sys.policy_db_get(name, groups).await?;
    iam.iam_sys.get_combined_policy(&policies).await
}

/// The error reply for any error of a call: `.map_err(failWith(&c))`.
pub(crate) fn fail_with<E: Into<Error>>(call: &AdminCall) -> impl Fn(E) -> AdminErr + '_ {
    move |err| call.fail_err(&err.into())
}

/// The JSON encoding of a value and a newline: what `json.NewEncoder(w).Encode(v)` writes.
pub fn encode_json_line<T: Serialize>(value: &T) -> Vec<u8> {
    let mut line = serde_json::to_vec(value).expect("a map of policies serializes to JSON");
    line.push(b'\n');
    line
}

// setReqInfoPolicyName will set the given policyName as a tag on the context's request info,
// so that it appears in audit logs.
pub(crate) fn set_req_info_policy_name(ctx: &Ctx, policy_name: &str) {
    let req_info = logger::get_req_info(ctx);
    req_info.set_tags("policyName", policy_name);
}

// ---- local stand-ins for Go std helpers used above (private to this file) ----

/// The JSON of a policy (or a policy document), indented with one space. A policy is a tree of strings, sets and lists that
/// always serializes.
pub(super) fn policy_indented<T: Serialize>(value: &T) -> Vec<u8> {
    let mut buffer = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    value.serialize(&mut serde_json::Serializer::with_formatter(&mut buffer, formatter)).expect("a policy serializes to JSON");
    buffer
}

// errors.Is(err, os.ErrNotExist)
pub(super) fn os_err_not_exist_is(err: &Error) -> bool {
    s3lite_errkit::find::<_, std::io::Error>(&err).map(|error| error.kind() == std::io::ErrorKind::NotFound).unwrap_or(false)
}
