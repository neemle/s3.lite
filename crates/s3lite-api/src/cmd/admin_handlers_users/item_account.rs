use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr};
use crate::admin_types;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::RequestError;
use s3lite_types::reloc::api_errors::ERR_ADMIN_INVALID_ARGUMENT;
use crate::internal::auth;
use crate::internal::config::dns;
use crate::cmd::admin_handlers_users::constants::{ALL_SVC_ACCTS_FILE, IAM_ASSETS_DIR};
use crate::cmd::admin_handlers_users::service_policy::os_err_not_exist_is;

/// The site replication item of a change of an internal user.
pub fn user_change_item(access_key: &str, user_req: Option<admin_types::AddOrUpdateUserReq>, is_delete: bool, updated_at: Timestamp) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_IAM_USER.to_string(),
        iam_user: Some(admin_types::SRIAMUser { access_key: access_key.to_string(), is_delete_req: is_delete, user_req: user_req, ..Default::default() }),
        updated_at: updated_at,
        ..Default::default()
    }
}

/// The site replication item of a change of a group.
pub fn group_change_item(update_req: admin_types::GroupAddRemove, updated_at: Timestamp) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_GROUP_INFO.to_string(),
        group_info: Some(admin_types::SRGroupInfo { update_req: update_req, ..Default::default() }),
        updated_at: updated_at,
        ..Default::default()
    }
}

// SetGroupStatus - PUT /api/v1/groups/{group}/status?status=enabled
pub fn set_group_status_admin_action(status: &str) -> policy::AdminAction {
    if admin_types::GroupStatus::from(status) == admin_types::GROUP_DISABLED {
        return policy::DISABLE_GROUP_ADMIN_ACTION;
    }
    policy::ENABLE_GROUP_ADMIN_ACTION
}

// SetUserStatus - PUT /api/v1/users/{accessKey}/status?status=[enabled|disabled]
pub fn set_user_status_admin_action(status: &str) -> policy::AdminAction {
    if admin_types::AccountStatus::from(status) == admin_types::ACCOUNT_DISABLED {
        return policy::DISABLE_USER_ADMIN_ACTION;
    }
    policy::ENABLE_USER_ADMIN_ACTION
}

/// The reply of a created service account: its credentials.
pub fn add_service_account_resp(new_cred: &auth::Credentials) -> admin_types::AddServiceAccountResp {
    admin_types::AddServiceAccountResp {
        credentials: admin_types::Credentials { access_key: new_cred.access_key.clone(), secret_key: new_cred.secret_key.clone(), expiration: new_cred.expiration, ..Default::default() },
        ..Default::default()
    }
}

/// The site replication item of a new service account.
pub fn new_service_account_item(new_cred: &auth::Credentials, options: &NewServiceAccountOpts, create_req: &admin_types::AddServiceAccountReq, updated_at: Timestamp) -> admin_types::SRIAMItem {
    let create = admin_types::SRSvcAccCreate {
        parent: new_cred.parent_user.clone(),
        access_key: new_cred.access_key.clone(),
        secret_key: new_cred.secret_key.clone(),
        groups: new_cred.groups.clone(),
        name: new_cred.name.clone(),
        description: new_cred.description.clone(),
        claims: options.claims.clone().into_iter().collect(),
        session_policy: admin_types::SRSessionPolicy::from(create_req.policy.clone()),
        status: auth::ACCOUNT_ON.to_string(),
        expiration: create_req.expiration,
        ..Default::default()
    };
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_SVC_ACC.to_string(),
        svc_acc_change: Some(admin_types::SRSvcAccChange { create: Some(create), ..Default::default() }),
        updated_at: updated_at,
        ..Default::default()
    }
}

/// The site replication item of an updated service account.
pub(super) fn updated_service_account_item(access_key: &str, updated_at: Timestamp) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_SVC_ACC.to_string(),
        svc_acc_change: Some(admin_types::SRSvcAccChange { update: Some(admin_types::SRSvcAccUpdate { access_key: access_key.to_string(), ..Default::default() }), ..Default::default() }),
        updated_at: updated_at,
        ..Default::default()
    }
}

/// An entry of the service account list.
pub fn service_account_info(svc: &auth::Credentials) -> admin_types::ServiceAccountInfo {
    admin_types::ServiceAccountInfo {
        description: svc.description.clone(),
        parent_user: svc.parent_user.clone(),
        name: svc.name.clone(),
        account_status: svc.status.clone(),
        access_key: svc.access_key.clone(),
        implied_policy: svc.is_implied_policy(),
        expiration: Some(svc.expiration),
        ..Default::default()
    }
}

/// The site replication item of a deleted service account.
pub(super) fn deleted_service_account_item(access_key: &str) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_SVC_ACC.to_string(),
        svc_acc_change: Some(admin_types::SRSvcAccChange { delete: Some(admin_types::SRSvcAccDelete { access_key: access_key.to_string(), ..Default::default() }), ..Default::default() }),
        updated_at: utc_now(),
        ..Default::default()
    }
}

/// Which access keys a list type asks for: STS keys and service accounts (none of both lists the users only), or none for a
/// list type that does not exist.
pub fn access_key_list_kinds(list_type: &str) -> Option<(bool, bool)> {
    match list_type {
        admin_types::ACCESS_KEY_LIST_USERS_ONLY => Some((false, false)),
        admin_types::ACCESS_KEY_LIST_STS_ONLY => Some((true, false)),
        admin_types::ACCESS_KEY_LIST_SVCACC_ONLY => Some((false, true)),
        admin_types::ACCESS_KEY_LIST_ALL => Some((true, true)),
        _ => None,
    }
}

/// An entry of the access key list.
pub fn access_key_info(cred: &auth::Credentials) -> admin_types::ServiceAccountInfo {
    admin_types::ServiceAccountInfo { access_key: cred.access_key.clone(), expiration: Some(cred.expiration), ..Default::default() }
}

/// The condition values of the policy checks of the account information (the request carries no listing prefix or delimiter).
pub(super) fn account_cond_values(iam: &IamState, call: &AdminCall, cred: &auth::Credentials) -> HashMap<String, Vec<String>> {
    get_condition_values(iam, &call.head, "", cred)
}

/// The buckets of the DNS federation, sorted by name.
pub(super) async fn federated_buckets(call: &AdminCall, dns_config: &dyn dns::Store) -> std::result::Result<Vec<BucketInfo>, AdminErr> {
    let dns_buckets = match dns_config.list_all().await {
        Ok(policy_names) => policy_names,
        Err(error) if is_err_ignored(&error, &[&dns::DnsError::NoEntriesFound, &dns::DnsError::DomainMissing]) => Default::default(),
        Err(error) => return Err(call.fail_err(&error)),
    };
    let mut buckets: Vec<BucketInfo> = dns_buckets.values().map(|rec| BucketInfo { name: rec[0].key.clone(), created: rec[0].creation_date.clone(), ..Default::default() }).collect();
    buckets.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(buckets)
}

/// The body of a policy upload: its length must be declared and within the policy limit.
pub(super) async fn read_policy_body(call: &mut AdminCall) -> std::result::Result<Vec<u8>, AdminErr> {
    // Error out if Content-Length is missing.
    let length = call.request.content_length();
    if length <= 0 {
        return Err(call.fail(ERR_MISSING_CONTENT_LENGTH));
    }
    // Error out if Content-Length is beyond allowed size.
    if length > MAX_BUCKET_POLICY_SIZE {
        return Err(call.fail(ERR_ENTITY_TOO_LARGE));
    }
    call.body(usize::try_from(length).unwrap_or_default()).await.map(|body| body.to_vec())
}

/// The site replication item of a policy set on a user or a group.
pub(super) fn policy_mapping_item(entity: (&str, bool), policy: (&str, IAMUserType), updated_at: Timestamp) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.to_string(),
        policy_mapping: Some(admin_types::SRPolicyMapping {
            user_or_group: entity.0.to_string(),
            user_type: policy.1 as i32,
            is_group: entity.1,
            policy: policy.0.to_string(),
            ..Default::default()
        }),
        updated_at: updated_at,
        ..Default::default()
    }
}

/// Whether the operation of the route attaches (`attach`) or detaches (`detach`) policies.
pub fn is_attach_operation(call: &AdminCall) -> std::result::Result<bool, AdminErr> {
    match call.var("operation").as_str() {
        "attach" => Ok(true),
        "detach" => Ok(false),
        _ => Err(call.fail(ERR_ADMIN_INVALID_ARGUMENT)),
    }
}

/// The reply of a change of policy associations: the names that were attached or detached, and when.
pub fn policy_association_resp(is_attach: bool, updated_at: Timestamp, names: Vec<String>) -> admin_types::PolicyAssociationResp {
    let mut response = admin_types::PolicyAssociationResp { updated_at: updated_at, ..Default::default() };
    if is_attach {
        response.policies_attached = names;
    } else {
        response.policies_detached = names;
    }
    response
}

/// The type of the tokens to revoke: the one of the request, or, for the tokens of an STS caller itself, the one its claims name.
pub(super) fn infer_token_revoke_type(call: &AdminCall, cred: &auth::Credentials, requested: String, self_revoke: (bool, bool)) -> std::result::Result<String, AdminErr> {
    let (is_token_self_revoke, full_revoke) = self_revoke;
    if !is_token_self_revoke || !requested.is_empty() || full_revoke {
        return Ok(requested);
    }
    // Infer token revoke type from the request if requestor is STS.
    let inferred = cred.is_temp().then(|| cred.claims.get(TOKEN_REVOKE_TYPE_CLAIM).and_then(|claim| claim.as_str()).unwrap_or_default().to_string()).unwrap_or_default();
    if inferred.is_empty() {
        return Err(call.fail(ERR_NO_TOKEN_REVOKE_TYPE));
    }
    Ok(inferred)
}

/// The export record of a built-in user: the secret key and the status the credential has now.
pub(super) fn exported_user(uid: &UserIdentity) -> admin_types::AddOrUpdateUserReq {
    // Export current credential status
    let status = if uid.credentials.status == auth::ACCOUNT_OFF { admin_types::ACCOUNT_DISABLED } else { admin_types::ACCOUNT_ENABLED };
    admin_types::AddOrUpdateUserReq { secret_key: uid.credentials.secret_key.clone(), status, ..Default::default() }
}

/// The JSON of an IAM document: maps of strings to records, which always serialize.
pub(super) fn json_document<T: Serialize>(document: &T) -> Vec<u8> {
    serde_json::to_vec(document).expect("an IAM document serializes to JSON")
}

/// The error reply of a file of the import that cannot be read (the API error code and the cause).
pub(super) fn import_fail(call: &AdminCall, code: APIErrorCode, error: impl std::fmt::Display, file: &str, entity: &str) -> AdminErr {
    call.fail_api(import_error_with_api_err(&call.ctx, code, error, file, entity))
}

/// The error reply of an entity of the import that cannot be applied.
pub(super) fn import_failed(call: &AdminCall, error: impl std::fmt::Display, file: &str, entity: &str) -> AdminErr {
    call.fail_api(import_error(&call.ctx, error, file, entity))
}

/// The error reply of a policy of the import that cannot be applied: a refused name is an error of the request.
pub(super) fn policy_import_failed(call: &AdminCall, error: &anyhow::Error, file: &str, entity: &str) -> AdminErr {
    if s3lite_errkit::has(error, &RequestError::InvalidArgument) {
        return import_fail(call, ERR_ADMIN_INVALID_ARGUMENT, error, file, entity);
    }
    import_failed(call, error, file, entity)
}

/// The JSON document of a file of the import, or none when the zip has no such file.
pub(super) fn zip_entry_json<T: serde::de::DeserializeOwned>(call: &AdminCall, zr: &mut ZipIn, file: &str) -> std::result::Result<Option<T>, AdminErr> {
    let mut entry = match zr.open(&path_join(&[IAM_ASSETS_DIR, file])) {
        Err(error) if os_err_not_exist_is(&error) => return Ok(None),
        Err(error) => return Err(import_fail(call, ERR_INVALID_REQUEST, &error, file, "")),
        Ok(entry) => entry,
    };
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut entry, &mut data).map_err(|error| import_fail(call, ERR_INVALID_REQUEST, &error, file, ""))?;
    serde_json::from_slice(&data).map(Some).map_err(|error| import_fail(call, ERR_ADMIN_CONFIG_BAD_JSON, &error, file, ""))
}

/// The names of the policies of a mapping value (`a,b`).
pub fn mapped_policy_names(policies: &str) -> Vec<String> {
    policies.split(",").map(std::string::ToString::to_string).collect()
}

/// The session policy of an imported service account (none when the request has none).
pub(super) fn imported_session_policy(call: &AdminCall, svc_acct_req: &admin_types::SRSvcAccCreate, user: &str) -> std::result::Result<Option<policy::Policy>, AdminErr> {
    if svc_acct_req.session_policy.is_empty() {
        return Ok(None);
    }
    parse_policy_snapshot_bytes(&svc_acct_req.session_policy).map(Some).map_err(|error| import_failed(call, &error, ALL_SVC_ACCTS_FILE, user))
}
