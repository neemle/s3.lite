use crate::*;
use crate::prelude::*;
use s3lite_time::Timestamp;
use s3lite_kernel::domain::kernel::objnames::has_bad_path_component;
use s3lite_types::domain::types::RequestError;
use s3lite_types::reloc::iam::is_iam_root_record_path;
use crate::iam_revision::iam_user_revocation::IamUserRevocation;
use crate::iam_revision::iam_group_revocation::IamGroupRevocation;
use crate::iam_revision::iam_expire_identity::IamExpireIdentity;
use crate::iam_revision::iam_identity_edit::IamIdentityEdit;
use std::any::Any;
use crate::internal::auth;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::IamRevision;
use s3lite_ports::cmd::iam_cache::{IamReplicationAt, iam_replication_time};
use crate::admin_types;
use crate::iam_revision::constants::{DELETION_REPLAY_ORDER, IAM_PARENT_REVOCATION_CLAIM};
use crate::iam_revision::iam_revision_target::IamRevisionTarget;
use crate::iam_revision::iam_revision_error::IamRevisionError;
use crate::iam_revision::revision_write::RevisionWrite;

pub fn with_iam_replication_time(ctx: &Ctx, at: Timestamp) -> Ctx {
    ctx.with_value(IamReplicationAt(at))
}

pub fn iam_replication_error(err: Error) -> Option<Error> {
    if s3lite_errkit::has(&err, &IamRevisionError::StaleUpdate) {
        // Retrying an obsolete event cannot change the result.
        return None;
    }
    Some(wrap_sr_err(err).into())
}

pub async fn load_iam_revision(ctx: &Ctx, store: &dyn IAMStorageAPI, path: &str) -> Result<IamRevision> {
    let mut revision = IamRevision::default();
    match store.load_iam_config(ctx, &mut revision, path).await {
        Err(error) if !s3lite_errkit::has(&error, &ConfigError::NotFound) => Err(error),
        _ => Ok(revision),
    }
}

pub async fn set_iam_parent_revocation_claim(auth: &AuthCtx<'_>, ctx: &Ctx, store: &dyn IAMStorageAPI, parent: &str, claims: &mut HashMap<String, serde_json::Value>) -> Result<()> {
    claims.remove(IAM_PARENT_REVOCATION_CLAIM);
    // (the callers name a parent: a service account always has one)
    if parent == auth.active_cred().read().access_key {
        return Ok(());
    }
    let revision = load_iam_revision(ctx, store, &get_user_identity_path(parent, REG_USER)).await?;
    if revision.deleted {
        return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
    }
    if !revision.revoked_before.is_zero() {
        claims.insert(IAM_PARENT_REVOCATION_CLAIM.to_string(), serde_json::Value::String(revision.revoked_before.to_rfc3339_nano()));
    }
    Ok(())
}

pub fn iam_credential_survives_revocation(credentials: &auth::Credentials, at: Timestamp) -> bool {
    if at.is_zero() {
        return true;
    }
    let claim = credentials.claims.get(IAM_PARENT_REVOCATION_CLAIM).and_then(|value| value.as_str()).unwrap_or("").to_string();
    match s3lite_time::Timestamp::parse_rfc3339(&claim) {
        Ok(issued_after) => !issued_after.is_before(&at),
        Err(_) => false,
    }
}

// Parent revocations delete old children even if an offline peer has edited
// them later. Preserve children that prove issuance after this revocation.
pub fn iam_child_deletion_context(ctx: Ctx, child: &UserIdentity) -> (Ctx, bool) {
    let mut ctx = ctx;
    let (at, replicated) = iam_replication_time(&ctx);
    if replicated {
        if !at.is_zero() && iam_credential_survives_revocation(&child.credentials, at.clone()) {
            return (ctx, false);
        }
        if child.updated_at.is_after(&at) {
            ctx = with_iam_replication_time(&ctx, child.updated_at.clone());
        }
    }
    (ctx, true)
}

// A delayed service account or STS event must not outlive deletion of its
// built-in parent. The caller must populate Claims from the verified token.
pub async fn check_iam_parent_revision(auth: &AuthCtx<'_>, ctx: &Ctx, store: &dyn IAMStorageAPI, credentials: &auth::Credentials) -> Result<()> {
    let parent = credentials.parent_user.clone();
    if parent.is_empty() || parent == auth.active_cred().read().access_key {
        return Ok(());
    }
    let revision = load_iam_revision(ctx, store, &get_user_identity_path(&parent, REG_USER)).await?;
    if revision.deleted || !iam_credential_survives_revocation(credentials, revision.revoked_before.clone()) {
        return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
    }
    Ok(())
}

// Writes the record timestamp back into whichever IAM record `item` holds.
pub(super) fn set_iam_record_updated_at(item: &mut (dyn Any + Send + Sync), updated_at: &Timestamp) {
    if let Some(identity) = item.downcast_mut::<UserIdentity>() {
        identity.updated_at = updated_at.clone();
    } else if let Some(group) = item.downcast_mut::<GroupInfo>() {
        group.updated_at = updated_at.clone();
    } else if let Some(mapped_policy) = item.downcast_mut::<MappedPolicy>() {
        mapped_policy.updated_at = updated_at.clone();
    } else if let Some(policy_doc) = item.downcast_mut::<PolicyDoc>() {
        policy_doc.update_date = updated_at.clone();
    }
}

fn is_iam_removal(item: &(dyn Any + Send + Sync)) -> bool {
    item.is::<IamUserRevocation>() || item.is::<IamGroupRevocation>() || item.is::<IamExpireIdentity>()
        || item.downcast_ref::<UserIdentity>().is_some_and(|record| record.deleted)
        || item.downcast_ref::<GroupInfo>().is_some_and(|record| record.deleted)
        || item.downcast_ref::<MappedPolicy>().is_some_and(|record| record.deleted)
        || item.downcast_ref::<PolicyDoc>().is_some_and(|record| record.deleted)
}

// A record under a name that a write refuses may be stored already: it can be removed. An edit passes too, as it
// refuses an absent record by itself and so never creates one. Nothing else is written.
async fn check_removal_of_stored(
    ctx: &Ctx,
    store: &dyn IAMStorageAPI,
    path: &str,
    item: &(dyn Any + Send + Sync),
) -> Result<()> {
    if item.is::<IamIdentityEdit>() {
        return Ok(());
    }
    let mut stored = IamRevision::default();
    if is_iam_removal(item) && store.load_iam_config(ctx, &mut stored, path).await.is_ok() {
        return Ok(());
    }
    Err(anyhow::Error::new(RequestError::InvalidArgument))
}

// Update the caller's record with the persisted revision before it is cached. Every write of an IAM record comes
// through here, so a name that would leave the folder of its record, or that names no record, is refused here.
pub async fn save_iam_revision(auth: &AuthCtx<'_>, ctx: &Ctx, store: &dyn IAMStorageAPI, target: IamRevisionTarget<'_>, item: &mut (dyn Any + Send + Sync)) -> Result<()> {
    let IamRevisionTarget { path, opts } = target;
    let ctx = ctx.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
    let cancel = ctx.clone();
    let _cancel = scopeguard::guard((), |_| cancel.cancel());
    if has_bad_path_component(path) || is_iam_root_record_path(path) {
        check_removal_of_stored(&ctx, store, path, item).await?;
    }

    let mut write = RevisionWrite { auth, store, ctx, path, opts, previous: IamRevision::default(), retained: false };
    let _lock_guard = write.lock_revision().await?;
    write.previous = load_iam_revision(&write.ctx, store, path).await?;
    write.save(item).await
}

// trimIAMKey strips the config `prefix` and the trailing `suffix` (the identity file name) from `path`.
pub(super) fn trim_iam_key<'a>(path: &'a str, prefix: &str, suffix: &str) -> &'a str {
    let rest = path.strip_prefix(prefix).unwrap_or(path);
    rest.strip_suffix(suffix).unwrap_or(rest)
}

pub fn iam_deletion_item(iam: &IamState, path: &str, revision: IamRevision) -> (admin_types::SRIAMItem, bool) {
    let mut revision = revision;
    let mut item = admin_types::SRIAMItem::default();
    if (path.starts_with(IAM_CONFIG_USERS_PREFIX) || path.starts_with(IAM_CONFIG_GROUPS_PREFIX)) && !revision.revoked_before.is_zero() {
        // Recreating a parent does not cancel its older revocation of derived
        // credentials. Replay this boundary even after the parent is live again.
        revision.deleted = true;
        revision.updated_at = revision.revoked_before.clone();
        revision.update_date = Timestamp::default();
    }
    if !revision.deleted {
        return (item, false);
    }
    item.updated_at = revision.timestamp();
    let described = describe_deletion(iam, path, &revision, &mut item);
    (item, described)
}

// Fills the replication item of the deletion of the record at `path`; false when the record is not a replicated deletion.
fn describe_deletion(iam: &IamState, path: &str, revision: &IamRevision, item: &mut admin_types::SRIAMItem) -> bool {
    if path.starts_with(IAM_CONFIG_USERS_PREFIX) {
        describe_user_deletion(path, item)
    } else if path.starts_with(IAM_CONFIG_STS_PREFIX) {
        describe_sts_deletion(path, revision, item)
    } else if path.starts_with(IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX) {
        describe_service_account_deletion(iam, path, revision, item)
    } else if path.starts_with(IAM_CONFIG_GROUPS_PREFIX) {
        describe_group_deletion(path, item)
    } else if path.starts_with(IAM_CONFIG_POLICIES_PREFIX) {
        item.type_ = admin_types::SRIAM_ITEM_POLICY.to_string();
        item.name = trim_iam_key(path, IAM_CONFIG_POLICIES_PREFIX, &format!("/{IAM_POLICY_FILE}")).to_string();
        true
    } else if path.starts_with(IAM_CONFIG_POLICY_DB_PREFIX) {
        describe_mapping_deletion(path, item)
    } else {
        // Other config paths do not represent replicated IAM deletions.
        false
    }
}

fn describe_user_deletion(path: &str, item: &mut admin_types::SRIAMItem) -> bool {
    let name = trim_iam_key(path, IAM_CONFIG_USERS_PREFIX, &format!("/{IAM_IDENTITY_FILE}"));
    item.type_ = admin_types::SRIAM_ITEM_IAM_USER.to_string();
    item.iam_user = Some(admin_types::SRIAMUser { access_key: name.to_string(), is_delete_req: true, ..Default::default() });
    true
}

fn describe_sts_deletion(path: &str, revision: &IamRevision, item: &mut admin_types::SRIAMItem) -> bool {
    if !revision.expires_at.is_zero() && utc_now().is_after(&revision.expires_at) {
        return false;
    }
    item.type_ = IAM_STS_DELETE_TYPE.to_string();
    item.name = trim_iam_key(path, IAM_CONFIG_STS_PREFIX, &format!("/{IAM_IDENTITY_FILE}")).to_string();
    true
}

fn describe_service_account_deletion(iam: &IamState, path: &str, revision: &IamRevision, item: &mut admin_types::SRIAMItem) -> bool {
    let name = trim_iam_key(path, IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX, &format!("/{IAM_IDENTITY_FILE}"));
    if name == SITE_REPLICATOR_SVC_ACC || revision.credentials.parent_user == iam.active_cred.read().access_key {
        return false;
    }
    item.type_ = admin_types::SRIAM_ITEM_SVC_ACC.to_string();
    item.svc_acc_change = Some(admin_types::SRSvcAccChange { delete: Some(admin_types::SRSvcAccDelete { access_key: name.to_string(), ..Default::default() }), ..Default::default() });
    true
}

fn describe_group_deletion(path: &str, item: &mut admin_types::SRIAMItem) -> bool {
    let name = trim_iam_key(path, IAM_CONFIG_GROUPS_PREFIX, &format!("/{IAM_GROUP_MEMBERS_FILE}"));
    item.type_ = admin_types::SRIAM_ITEM_GROUP_INFO.to_string();
    item.group_info = Some(admin_types::SRGroupInfo { update_req: admin_types::GroupAddRemove { group: name.to_string(), is_remove: true, ..Default::default() }, ..Default::default() });
    true
}

fn describe_mapping_deletion(path: &str, item: &mut admin_types::SRIAMItem) -> bool {
    let Some((prefix, name)) = path.strip_prefix(IAM_CONFIG_POLICY_DB_PREFIX).unwrap_or(path).split_once('/') else {
        return false;
    };
    let user_type = match prefix {
        "sts-users" => STS_USER,
        "service-accounts" => SVC_USER,
        _ => REG_USER,
    };
    item.type_ = admin_types::SRIAM_ITEM_POLICY_MAPPING.to_string();
    item.policy_mapping = Some(admin_types::SRPolicyMapping { user_or_group: name.strip_suffix(".json").unwrap_or(name).to_string(), user_type: user_type as i32, is_group: prefix == "groups", ..Default::default() });
    true
}

pub fn iam_deletion_path(item: &admin_types::SRIAMItem) -> String {
    let path = match item.type_.as_str() {
        IAM_STS_DELETE_TYPE => Some(get_user_identity_path(&item.name, STS_USER)),
        admin_types::SRIAM_ITEM_IAM_USER => item.iam_user.as_ref().filter(|user| user.is_delete_req).map(|user| get_user_identity_path(&user.access_key, REG_USER)),
        admin_types::SRIAM_ITEM_SVC_ACC => item.svc_acc_change.as_ref().and_then(|change| change.delete.as_ref()).map(|deleted| get_user_identity_path(&deleted.access_key, SVC_USER)),
        admin_types::SRIAM_ITEM_GROUP_INFO => item.group_info.as_ref().filter(|group| group.update_req.is_remove && group.update_req.members.is_empty()).map(|group| get_group_info_path(&group.update_req.group)),
        admin_types::SRIAM_ITEM_POLICY => item.policy.is_empty().then(|| get_policy_doc_path(&item.name)),
        admin_types::SRIAM_ITEM_POLICY_MAPPING => item.policy_mapping.as_ref().filter(|mapping| mapping.policy.is_empty()).map(|mapping| get_mapped_policy_path(&mapping.user_or_group, IAMUserType::from(mapping.user_type), mapping.is_group)),
        _ => None,
    };
    path.unwrap_or_default()
}

// The replication item of a deletion; a user or group that is live again goes out as the revocation boundary it left.
fn deletion_replication_item(item: admin_types::SRIAMItem, revision: &IamRevision) -> IamReplicationItem {
    let mut out = IamReplicationItem { sriam_item: item.clone(), ..Default::default() };
    if item.type_ == IAM_STS_DELETE_TYPE {
        out.sts_expires_at = revision.expires_at.clone();
    }
    if item.type_ == admin_types::SRIAM_ITEM_IAM_USER && !revision.deleted {
        out.type_ = IAM_USER_BOUNDARY_TYPE.to_string();
        out.iam_user = None;
        out.user_revocation = Some(IamUserBoundary { user: item.iam_user.as_ref().unwrap().access_key.clone(), before: revision.revoked_before.clone() });
    }
    if item.type_ == admin_types::SRIAM_ITEM_GROUP_INFO && !revision.deleted {
        out.type_ = IAM_GROUP_BOUNDARY_TYPE.to_string();
        out.group_info = None;
        out.group_revocation = Some(IamGroupBoundary { group: item.group_info.as_ref().unwrap().update_req.group.clone(), before: revision.revoked_before.clone() });
    }
    out
}

// The deletions the revision index remembers, as replication items in replay order.
pub fn deletion_replication_items(iam: &IamState, snapshot: &HashMap<String, IamRevision>) -> Vec<IamReplicationItem> {
    let mut paths: Vec<&String> = snapshot.keys().collect();
    paths.sort();
    let mut by_type: HashMap<String, Vec<IamReplicationItem>> = HashMap::new();
    for path in paths {
        let revision = snapshot.get(path).cloned().unwrap_or_default();
        let (item, described) = iam_deletion_item(iam, path, revision.clone());
        if !described {
            continue;
        }
        by_type.entry(item.type_.clone()).or_default().push(deletion_replication_item(item, &revision));
    }
    DELETION_REPLAY_ORDER.iter().filter_map(|item_type| by_type.get(*item_type)).flatten().cloned().collect()
}

#[cfg(test)]
#[path = "iam_deletion_tests.rs"]
mod iam_deletion_tests;
