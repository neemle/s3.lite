//! The names in the IAM items that a peer sends become folders and files of IAM records.
use super::world_tests::{reader_policy, world_with_peer};
use crate::{REG_USER, admin_types};
use s3lite_time::Timestamp;
use s3lite_types::domain::types::RequestError;
use s3lite_types::reloc::api_errors::ERR_INTERNAL_ERROR;

const BAD: &str = "../spare/zz";

fn item(kind: &str) -> admin_types::SRIAMItem {
    let updated_at = Timestamp::now() + chrono::Duration::hours(1);
    admin_types::SRIAMItem { type_: kind.into(), updated_at, ..Default::default() }
}

fn policy_item() -> admin_types::SRIAMItem {
    let policy = serde_json::to_vec(&reader_policy()).unwrap();
    admin_types::SRIAMItem { name: BAD.into(), policy, ..item(admin_types::SRIAM_ITEM_POLICY) }
}

fn user_item() -> admin_types::SRIAMItem {
    let request = admin_types::AddOrUpdateUserReq { secret_key: "spare-user-secret".into(), status: "enabled".to_string().into(), ..Default::default() };
    let user = admin_types::SRIAMUser { access_key: BAD.into(), is_delete_req: false, user_req: Some(request) };
    admin_types::SRIAMItem { iam_user: Some(user), ..item(admin_types::SRIAM_ITEM_IAM_USER) }
}

fn group_item() -> admin_types::SRIAMItem {
    let update_req = admin_types::GroupAddRemove { group: BAD.into(), members: vec!["alice".into()], status: admin_types::GROUP_ENABLED, is_remove: false };
    let group = admin_types::SRGroupInfo { update_req };
    admin_types::SRIAMItem { group_info: Some(group), ..item(admin_types::SRIAM_ITEM_GROUP_INFO) }
}

fn account_item() -> admin_types::SRIAMItem {
    let create = admin_types::SRSvcAccCreate { parent: "alice".into(), access_key: BAD.into(), secret_key: "spare-key-secret".into(), status: "on".into(), ..Default::default() };
    let account = admin_types::SRSvcAccChange { create: Some(create), ..Default::default() };
    admin_types::SRIAMItem { svc_acc_change: Some(account), ..item(admin_types::SRIAM_ITEM_SVC_ACC) }
}

fn mapping_item() -> admin_types::SRIAMItem {
    let mapping = admin_types::SRPolicyMapping { user_or_group: BAD.into(), user_type: REG_USER as i32, policy: "readers".into(), ..Default::default() };
    admin_types::SRIAMItem { policy_mapping: Some(mapping), ..item(admin_types::SRIAM_ITEM_POLICY_MAPPING) }
}

// The reply a peer gets: an invalid argument, under the code that every failure to apply an IAM item has.
fn refused_as_invalid(error: &anyhow::Error) -> bool {
    match error.downcast_ref::<crate::SRError>() {
        Some(reply) => reply.code == ERR_INTERNAL_ERROR && s3lite_errkit::has(reply.cause.as_ref(), &RequestError::InvalidArgument),
        None => s3lite_errkit::has(error, &RequestError::InvalidArgument),
    }
}

#[tokio::test]
async fn a_replicated_item_stores_no_record_under_a_name_with_a_dot_segment() {
    let (world, _peer) = world_with_peer().await;
    world.seed_iam().await;
    let items = [("policy", policy_item()), ("user", user_item()), ("group", group_item()), ("service account", account_item()), ("mapping", mapping_item())];
    let mut wrong = Vec::new();

    for (kind, sent) in items {
        let applied = world.site.peer_replicate_iam_item(sent).await;
        if !applied.as_ref().is_err_and(refused_as_invalid) {
            wrong.push(format!("{kind}: {applied:?}"));
        }
    }

    let outside: Vec<String> = world.objects.files.lock().unwrap().keys().filter(|path| path.contains("zz")).cloned().collect();
    assert!(wrong.is_empty() && outside.is_empty(), "{wrong:#?} {outside:?}");
}
