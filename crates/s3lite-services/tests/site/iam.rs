//! IAM changes made on one site arrive on the other through the hook of the site replication system.
use crate::fixture::{Linked, linked, rpc, system};
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, AddOrUpdateUserReq, GroupAddRemove, SRGroupInfo, SRIAMItem, SRIAMUser, SRPolicyMapping, SRSvcAccChange, SRSvcAccCreate, SRSvcAccDelete};
use s3lite_services::cmd::{MappedPolicyKey, NewServiceAccountOpts, REG_USER, parse_policy_strict_bytes};
use s3lite_sitepb::pb;
use s3lite_testkit::site_pair::SiteNode;

const READ_POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
const WRITE_POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

fn item(type_: &str) -> SRIAMItem {
    SRIAMItem { type_: type_.to_string(), ..Default::default() }
}

async fn put_policy(site: &SiteNode, name: &str, body: &[u8]) {
    let policy = parse_policy_strict_bytes(body).unwrap();
    let updated_at = site.server.app.iam.iam_sys.set_policy(&Ctx::background(), name, policy).await.unwrap();
    let change = SRIAMItem { name: name.to_string(), policy: body.to_vec(), updated_at, ..item(admin_types::SRIAM_ITEM_POLICY) };
    system(site).iam_change_hook(change).await.unwrap();
}

async fn put_user(site: &SiteNode, access_key: &str, secret_key: &str) {
    let request = AddOrUpdateUserReq { secret_key: secret_key.to_string(), status: "enabled".to_string().into(), ..Default::default() };
    let updated_at = site.server.app.iam.iam_sys.create_user(&Ctx::background(), access_key, request.clone()).await.unwrap();
    let user = SRIAMUser { access_key: access_key.to_string(), is_delete_req: false, user_req: Some(request) };
    system(site).iam_change_hook(SRIAMItem { iam_user: Some(user), updated_at, ..item(admin_types::SRIAM_ITEM_IAM_USER) }).await.unwrap();
}

fn has_policy(site: &SiteNode, name: &str) -> bool {
    site.server.app.iam.iam_sys.info_policy(name).is_ok()
}

async fn has_user(site: &SiteNode, access_key: &str) -> bool {
    site.server.app.iam.iam_sys.get_user_info(&Ctx::background(), access_key).await.is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_is_created_changed_and_removed_on_the_peer() {
    let Linked { first, second, .. } = linked("iam-policy").await;
    put_policy(&first, "reader", READ_POLICY).await;
    assert!(has_policy(&second, "reader"));
    put_policy(&first, "reader", WRITE_POLICY).await;
    let stored = second.server.app.iam.iam_sys.info_policy("reader").unwrap();
    assert!(String::from_utf8_lossy(&stored.policy).contains("s3:PutObject"));
    first.server.app.iam.iam_sys.delete_policy(&Ctx::background(), "reader", true).await.unwrap();
    system(&first).iam_change_hook(SRIAMItem { name: "reader".to_string(), updated_at: s3lite_time::Timestamp::now(), ..item(admin_types::SRIAM_ITEM_POLICY) }).await.unwrap();
    assert!(!has_policy(&second, "reader"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_is_created_disabled_and_deleted_on_the_peer() {
    let Linked { first, second, .. } = linked("iam-user").await;
    put_user(&first, "alice-key", "alice-secret-key").await;
    assert!(has_user(&second, "alice-key").await);
    let disabled = AddOrUpdateUserReq { status: "disabled".to_string().into(), ..Default::default() };
    let at = first.server.app.iam.iam_sys.set_user_status(&Ctx::background(), "alice-key", "disabled".to_string().into()).await.unwrap();
    let user = SRIAMUser { access_key: "alice-key".to_string(), is_delete_req: false, user_req: Some(disabled) };
    system(&first).iam_change_hook(SRIAMItem { iam_user: Some(user), updated_at: at, ..item(admin_types::SRIAM_ITEM_IAM_USER) }).await.unwrap();
    let info = second.server.app.iam.iam_sys.get_user_info(&Ctx::background(), "alice-key").await.unwrap();
    assert_eq!(info.status.to_string(), "disabled");
    first.server.app.iam.iam_sys.delete_user(&Ctx::background(), "alice-key", true).await.unwrap();
    let user = SRIAMUser { access_key: "alice-key".to_string(), is_delete_req: true, user_req: None };
    system(&first).iam_change_hook(SRIAMItem { iam_user: Some(user), updated_at: s3lite_time::Timestamp::now(), ..item(admin_types::SRIAM_ITEM_IAM_USER) }).await.unwrap();
    assert!(!has_user(&second, "alice-key").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_and_its_policy_mapping_reach_the_peer() {
    let Linked { first, second, .. } = linked("iam-group").await;
    put_policy(&first, "reader", READ_POLICY).await;
    put_user(&first, "alice-key", "alice-secret-key").await;
    let iam = &first.server.app.iam.iam_sys;
    let at = iam.add_users_to_group(&Ctx::background(), "devs", vec!["alice-key".to_string()]).await.unwrap();
    let update_req = GroupAddRemove { group: "devs".to_string(), members: vec!["alice-key".to_string()], status: "enabled".to_string().into(), is_remove: false };
    system(&first).iam_change_hook(SRIAMItem { group_info: Some(SRGroupInfo { update_req }), updated_at: at, ..item(admin_types::SRIAM_ITEM_GROUP_INFO) }).await.unwrap();
    let group = second.server.app.iam.iam_sys.get_group_description("devs").await.unwrap();
    assert_eq!(group.members, ["alice-key"]);
    let key = MappedPolicyKey { name: "devs", user_type: REG_USER, is_group: true };
    let mapped_at = iam.policy_db_set(&Ctx::background(), key, "reader").await.unwrap();
    let mapping = SRPolicyMapping { user_or_group: "devs".to_string(), user_type: REG_USER as i32, is_group: true, policy: "reader".to_string(), ..Default::default() };
    system(&first).iam_change_hook(SRIAMItem { policy_mapping: Some(mapping), updated_at: mapped_at, ..item(admin_types::SRIAM_ITEM_POLICY_MAPPING) }).await.unwrap();
    let mapped = second.server.app.iam.iam_sys.get_group_description("devs").await.unwrap();
    assert_eq!(mapped.policy, "reader");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_is_created_and_deleted_on_the_peer() {
    let Linked { first, second, .. } = linked("iam-svcacc").await;
    put_user(&first, "alice-key", "alice-secret-key").await;
    let options = NewServiceAccountOpts { access_key: "alice-svc".to_string(), secret_key: "alice-svc-secret".to_string(), ..Default::default() };
    let (_, at) = first.server.app.iam.iam_sys.new_service_account(&Ctx::background(), "alice-key", Vec::new(), options).await.unwrap();
    let create = SRSvcAccCreate { access_key: "alice-svc".to_string(), ..Default::default() };
    system(&first).iam_change_hook(SRIAMItem { svc_acc_change: Some(SRSvcAccChange { create: Some(create), ..Default::default() }), updated_at: at, ..item(admin_types::SRIAM_ITEM_SVC_ACC) }).await.unwrap();
    assert!(second.server.app.iam.iam_sys.get_service_account(&Ctx::background(), "alice-svc").await.is_ok());
    first.server.app.iam.iam_sys.delete_service_account(&Ctx::background(), "alice-svc", true).await.unwrap();
    let delete = SRSvcAccDelete { access_key: "alice-svc".to_string() };
    system(&first).iam_change_hook(SRIAMItem { svc_acc_change: Some(SRSvcAccChange { delete: Some(delete), ..Default::default() }), updated_at: s3lite_time::Timestamp::now(), ..item(admin_types::SRIAM_ITEM_SVC_ACC) }).await.unwrap();
    assert!(second.server.app.iam.iam_sys.get_service_account(&Ctx::background(), "alice-svc").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_of_an_unknown_kind_is_refused_by_the_peer() {
    let Linked { second, .. } = linked("iam-unknown").await;
    let document = serde_json::to_vec(&item("no-such-kind")).unwrap();
    let error = rpc(&second).replicate_iam_item(pb::Document { json: document.into() }).await.unwrap_err();
    assert_eq!(error.code(), tonic::Code::InvalidArgument);
    let broken = rpc(&second).replicate_iam_item(pb::Document { json: b"{".to_vec().into() }).await.unwrap_err();
    assert_eq!(broken.code(), tonic::Code::InvalidArgument);
}
