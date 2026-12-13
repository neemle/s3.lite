use crate::*;
use crate::prelude::*;
use crate::admin_types;
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;
use s3lite_types::reloc::iam::whole_built_in;
use s3lite_ports::cmd::iam_cache::IamRecordBoundary;
use crate::iam_replication_protocol::iam_revision_status::IamRevisionStatus;
use crate::iam_replication_protocol::iam_revision_batch_error::IamRevisionBatchError;
use crate::iam_replication_protocol::iam_group_snapshot::IamGroupSnapshot;

/// One call of the IAM revision protocol to a peer: its status (and, with a batch, the application of the items). The error is
/// the failure of the call, a peer that does not speak the protocol, or the failures of the items of the batch.
pub async fn execute_iam_revision_request(client: &SiteClient, batch: Option<&IamRevisionBatch>) -> (IamRevisionStatus, Result<()>) {
    iam_revision_response(client.iam_revisions(batch).await)
}

pub(super) fn iam_revision_response(response: Result<pb::IamRevisionsReply>) -> (IamRevisionStatus, Result<()>) {
    match response {
        Ok(reply) => acknowledged_revision_reply(reply),
        Err(error) => (IamRevisionStatus::default(), Err(error)),
    }
}

/// The status a peer's reply carries and what it says of the call: a peer that does not speak the protocol, or the failures
/// of the items of the batch.
pub fn acknowledged_revision_reply(reply: pb::IamRevisionsReply) -> (IamRevisionStatus, Result<()>) {
    let status = IamRevisionStatus { version: reply.version, node: reply.node, instance: reply.instance, digest: reply.digest };
    if status.version != IAM_REVISION_PROTOCOL || status.node.is_empty() || status.instance.is_empty() || status.digest.is_empty() {
        return (status, Err(anyhow!("peer did not acknowledge the IAM revision protocol")));
    }
    if !reply.errors.is_empty() {
        return (status, Err(IamRevisionBatchError { failures: reply.errors }.into()));
    }
    (status, Ok(()))
}

fn invalid_replication_request() -> Error {
    err_sr_invalid_request(anyhow::Error::new(RequestError::InvalidArgument))
}

// The context an item is applied under: its group snapshot flag and grants, and its revocation boundary.
fn replication_context(ctx: &Ctx, item: &IamReplicationItem) -> Result<Ctx> {
    let mut ctx = ctx.clone();
    if item.group_info.is_some() {
        if item.group_snapshot {
            ctx = ctx.with_value(IamGroupSnapshot);
        }
        // A nil map also explicitly denotes unknown legacy grants. Do not
        // turn an unrelated group edit into a new grant after a revocation.
        ctx = with_iam_group_grants(&ctx, item.group_grants.clone());
    }
    if !item.revoked_before.is_zero() {
        if item.revoked_before.is_after(&item.updated_at) {
            return Err(invalid_replication_request());
        }
        ctx = ctx.with_value(IamRecordBoundary(item.revoked_before.clone()));
    }
    Ok(ctx)
}

async fn apply_sts_revocation(iam_sys: &dyn IamHandle, ctx: &Ctx, item: &IamReplicationItem) -> Result<()> {
    if item.name.is_empty() || item.name.contains(['/', '\\']) || item.updated_at.is_zero() {
        return Err(invalid_replication_request());
    }
    if let Err(err) = iam_store_of(iam_sys).revoke_temp_user(&with_iam_replication_time(ctx, item.updated_at.clone()), &item.name, item.sts_expires_at.clone()).await {
        // A stale revocation is no failure: the peer holds a newer state already.
        return iam_replication_error(err).map_or(Ok(()), Err);
    }
    iam_sys.notify_for_user(ctx, &item.name, true).await;
    Ok(())
}

async fn apply_user_boundary(iam_sys: &dyn IamHandle, ctx: &Ctx, item: &IamReplicationItem) -> Result<()> {
    let Some(revocation) = item.user_revocation.as_ref().filter(|revocation| !revocation.user.is_empty() && !revocation.before.is_zero()) else {
        return Err(invalid_replication_request());
    };
    match iam_sys.delete_user(&with_iam_replication_time(ctx, revocation.before.clone()), &revocation.user, true).await {
        Ok(()) => Ok(()),
        Err(err) => iam_replication_error(err).map_or(Ok(()), Err),
    }
}

async fn apply_group_boundary(iam_sys: &dyn IamHandle, ctx: &Ctx, item: &IamReplicationItem) -> Result<()> {
    let Some(revocation) = item.group_revocation.as_ref().filter(|revocation| !revocation.group.is_empty() && !revocation.before.is_zero()) else {
        return Err(invalid_replication_request());
    };
    match iam_sys.remove_users_from_group(&with_iam_replication_time(ctx, revocation.before.clone()), &revocation.group, Vec::new()).await.1 {
        Ok(_) => Ok(()),
        Err(err) => iam_replication_error(err).map_or(Ok(()), Err),
    }
}

async fn apply_policy(auth: &AuthCtx<'_>, item: &IamReplicationItem) -> Result<()> {
    let site = &auth.site_replication_sys();
    if item.policy.is_empty() {
        return site.peer_add_policy_handler(&item.name, None, item.updated_at.clone()).await;
    }
    let policy = Some(whole_built_in(&item.name, parse_policy_snapshot_bytes(&item.policy)?)).filter(|whole| !whole.is_blank());
    site.peer_add_policy_handler(&item.name, policy, item.updated_at.clone()).await
}

pub async fn apply_iam_replication_item(auth: &AuthCtx<'_>, ctx: &Ctx, item: IamReplicationItem) -> Result<()> {
    let ctx = replication_context(ctx, &item)?;
    let iam_sys = auth.iam_sys().read().as_ref().unwrap().clone();
    match item.type_.as_str() {
        IAM_STS_DELETE_TYPE => apply_sts_revocation(&*iam_sys, &ctx, &item).await,
        IAM_USER_BOUNDARY_TYPE => apply_user_boundary(&*iam_sys, &ctx, &item).await,
        IAM_GROUP_BOUNDARY_TYPE => apply_group_boundary(&*iam_sys, &ctx, &item).await,
        _ => apply_site_item(auth, &item).await,
    }
}

// The items the site replication handlers of this node apply as they are.
async fn apply_site_item(auth: &AuthCtx<'_>, item: &IamReplicationItem) -> Result<()> {
    let site = &auth.site_replication_sys();
    match item.type_.as_str() {
        admin_types::SRIAM_ITEM_POLICY => apply_policy(auth, item).await,
        admin_types::SRIAM_ITEM_SVC_ACC => site.peer_svc_acc_change_handler(item.svc_acc_change.clone(), item.updated_at.clone()).await,
        admin_types::SRIAM_ITEM_POLICY_MAPPING => site.peer_policy_mapping_handler(item.policy_mapping.clone(), item.updated_at.clone()).await,
        admin_types::SRIAM_ITEM_STS_ACC => site.peer_sts_acc_handler(item.sts_credential.clone(), item.updated_at.clone()).await,
        admin_types::SRIAM_ITEM_IAM_USER => site.peer_iam_user_change_handler(item.iam_user.clone(), item.updated_at.clone()).await,
        admin_types::SRIAM_ITEM_GROUP_INFO => site.peer_group_info_change_handler(item.group_info.clone(), item.updated_at.clone()).await,
        _ => Err(invalid_replication_request()),
    }
}

/// The identity store of the IAM service behind the handle.
fn iam_store_of(iam_sys: &dyn IamHandle) -> Arc<IAMStoreSys> {
    iam_sys.hub_as_any().downcast_ref::<IAMSys>().expect("the installed IAM system is the IAMSys of this crate").store()
}
