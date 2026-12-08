use super::*;
use super::iam_apply::iam_revision_response;
use crate::{
    admin_types, new_iam_handle, new_iam_cache, peer_iam_revisions_of, AppState, AuthCtx,
    IAMObjectStore, IAMStoreSys, IamGroupBoundary, IamReplicationItem, IamRevisionBatch,
    IamRevisionIndex, IamUserBoundary, SRError, IAM_GROUP_BOUNDARY_TYPE, IAM_REVISION_PROTOCOL,
    IAM_STS_DELETE_TYPE, IAM_USER_BOUNDARY_TYPE, MAX_IAM_REVISION_BATCH,
};
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::typed_errors::{PeerError, RequestError};
use s3lite_types::reloc::api_errors::{ERR_INTERNAL_ERROR, ERR_SITE_REPLICATION_INVALID_REQUEST};
use s3lite_types::reloc::iam::SRV_USERS_SYS_TYPE;
use std::sync::Arc;

fn reply(version: i64, node: &str, instance: &str, digest: &str, errors: &[&str]) -> pb::IamRevisionsReply {
    pb::IamRevisionsReply {
        version,
        node: node.into(),
        instance: instance.into(),
        digest: digest.into(),
        errors: errors.iter().map(|error| (*error).to_string()).collect(),
    }
}

#[tokio::test]
async fn a_disconnected_peer_does_not_acknowledge_an_iam_revision_request() {
    let (stream, peer) = tokio::io::duplex(1024);
    let rpc = s3lite_sitepb::over(stream, "replication-unit-user", "unit-site-signing-key").unwrap();
    let client = crate::SiteClient::from_rpc(rpc, "https://peer.example".into());
    drop(peer);

    let (status, result) = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        execute_iam_revision_request(&client, None),
    ).await.expect("a closed peer stream returns promptly");
    assert!(result.is_err());
    assert_eq!(status.version, 0);
    assert!(status.node.is_empty() && status.instance.is_empty() && status.digest.is_empty());
}

#[test]
fn acknowledged_reply_requires_protocol_and_peer_identity() {
    let response = reply(IAM_REVISION_PROTOCOL, "node-a", "instance-1", "digest-a", &[]);
    let (status, outcome) = iam_revision_response(Ok(response));
    assert!(outcome.is_ok());
    assert_eq!((status.version, status.node.as_str(), status.instance.as_str(), status.digest.as_str()), (IAM_REVISION_PROTOCOL, "node-a", "instance-1", "digest-a"));

    for (invalid, expected) in [
        (reply(IAM_REVISION_PROTOCOL + 1, "node-a", "instance-1", "digest-a", &[]), (IAM_REVISION_PROTOCOL + 1, "node-a", "instance-1", "digest-a")),
        (reply(IAM_REVISION_PROTOCOL, "", "instance-1", "digest-a", &[]), (IAM_REVISION_PROTOCOL, "", "instance-1", "digest-a")),
        (reply(IAM_REVISION_PROTOCOL, "node-a", "", "digest-a", &[]), (IAM_REVISION_PROTOCOL, "node-a", "", "digest-a")),
        (reply(IAM_REVISION_PROTOCOL, "node-a", "instance-1", "", &[]), (IAM_REVISION_PROTOCOL, "node-a", "instance-1", "")),
    ] {
        let (status, outcome) = acknowledged_revision_reply(invalid);
        assert!(outcome.unwrap_err().to_string().contains("did not acknowledge"));
        assert_eq!((status.version, status.node.as_str(), status.instance.as_str(), status.digest.as_str()), expected);
    }
}

#[test]
fn acknowledged_reply_preserves_batch_failures_as_a_typed_error() {
    let (status, outcome) = acknowledged_revision_reply(reply(
        IAM_REVISION_PROTOCOL,
        "node-a",
        "instance-1",
        "digest-a",
        &["user write failed", "group update failed"],
    ));
    assert_eq!(status.node, "node-a");
    let error = outcome.unwrap_err();
    let batch = error.downcast_ref::<IamRevisionBatchError>().expect("batch failure type");
    assert_eq!(batch.failures, vec!["user write failed".to_string(), "group update failed".to_string()]);
    assert_eq!(batch.to_string(), "IAM revision batch: user write failed; group update failed");
    assert_eq!(IamRevisionBatchError::default().error(), "IAM revision batch: ");
}

#[test]
fn peer_progress_keeps_acknowledgements_for_the_same_incarnation_and_resets_for_a_new_one() {
    let status = |instance: &str| IamRevisionStatus {
        version: IAM_REVISION_PROTOCOL,
        node: "node-a".into(),
        instance: instance.into(),
        digest: "digest-a".into(),
    };
    let mut progress = IamRevisionProgress::default();
    progress.observe_peer(&status("instance-1"));
    progress.acknowledged.insert("revision-7".into(), "digest-7".into());

    progress.observe_peer(&status("instance-1"));
    assert_eq!(progress.acknowledged.get("revision-7").map(String::as_str), Some("digest-7"));

    progress.observe_peer(&status("instance-2"));
    assert_eq!(progress.instances.get("node-a").map(String::as_str), Some("instance-2"));
    assert!(progress.acknowledged.is_empty(), "a restored peer incarnation must not inherit prior acknowledgements");
}

fn iam_without_storage() -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    *app.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(app)));
    app
}

fn replication_item(kind: &str, updated_at: Timestamp) -> IamReplicationItem {
    IamReplicationItem {
        sriam_item: admin_types::SRIAMItem { type_: kind.to_owned(), updated_at, ..Default::default() },
        ..Default::default()
    }
}

fn assert_invalid_request(error: anyhow::Error) {
    let error = error.downcast_ref::<SRError>().expect("site replication error");
    assert_eq!(error.code, ERR_SITE_REPLICATION_INVALID_REQUEST);
    assert_eq!(error.cause.downcast_ref::<RequestError>(), Some(&RequestError::InvalidArgument));
}

#[tokio::test]
async fn item_dispatch_rejects_a_revision_boundary_after_its_update() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let time = Timestamp::from_secs_nanos(10, 0);
    let mut item = replication_item(admin_types::SRIAM_ITEM_GROUP_INFO, time.clone());
    item.group_info = Some(admin_types::SRGroupInfo::default());
    item.group_snapshot = true;
    item.group_grants.insert("member-a".into(), time);
    item.revoked_before = Timestamp::from_secs_nanos(11, 0);

    let error = apply_iam_replication_item(&AuthCtx::of(&app), &ctx, item).await.unwrap_err();
    assert_invalid_request(error);
}

#[tokio::test]
async fn item_dispatch_accepts_a_group_snapshot_with_an_equal_revision_boundary() {
    let app = iam_without_storage();
    let ctx = Ctx::background();
    let time = Timestamp::from_secs_nanos(10, 0);
    let mut item = replication_item(admin_types::SRIAM_ITEM_GROUP_INFO, time.clone());
    item.group_info = Some(admin_types::SRGroupInfo {
        update_req: admin_types::GroupAddRemove {
            group: "readers".into(),
            members: vec!["member-a".into()],
            ..Default::default()
        },
    });
    item.group_snapshot = true;
    item.group_grants.insert("member-a".into(), time.clone());
    item.revoked_before = time;

    apply_iam_replication_item(&AuthCtx::of(app), &ctx, item.clone()).await.unwrap();
    item.group_snapshot = false;
    item.group_grants.clear();
    apply_iam_replication_item(&AuthCtx::of(app), &ctx, item).await.unwrap();
}

#[tokio::test]
async fn item_dispatch_reports_missing_revision_fields_and_unknown_item_kinds() {
    let app = iam_without_storage();
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();
    let time = Timestamp::from_secs_nanos(10, 0);
    let mut sts_without_time = replication_item(IAM_STS_DELETE_TYPE, Timestamp::default());
    sts_without_time.name = "temporary-user".into();
    let mut user_without_time = replication_item(IAM_USER_BOUNDARY_TYPE, time.clone());
    user_without_time.user_revocation = Some(IamUserBoundary { user: "member-a".into(), before: Timestamp::default() });
    let mut group_without_name = replication_item(IAM_GROUP_BOUNDARY_TYPE, time.clone());
    group_without_name.group_revocation = Some(IamGroupBoundary { group: String::new(), before: time.clone() });
    let items = [
        replication_item("unknown-revision-kind", time.clone()),
        replication_item(IAM_STS_DELETE_TYPE, time.clone()),
        sts_without_time,
        replication_item(IAM_USER_BOUNDARY_TYPE, time.clone()),
        user_without_time,
        replication_item(IAM_GROUP_BOUNDARY_TYPE, time),
        group_without_name,
    ];

    for item in items {
        assert_invalid_request(apply_iam_replication_item(&auth, &ctx, item).await.unwrap_err());
    }
}

#[tokio::test]
async fn valid_user_and_group_boundaries_surface_local_iam_readiness_errors() {
    let app = iam_without_storage();
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();
    let time = Timestamp::from_secs_nanos(10, 0);
    let mut user = replication_item(IAM_USER_BOUNDARY_TYPE, time.clone());
    user.user_revocation = Some(IamUserBoundary { user: "member-a".into(), before: time.clone() });
    let mut group = replication_item(IAM_GROUP_BOUNDARY_TYPE, time.clone());
    group.group_revocation = Some(IamGroupBoundary { group: "readers".into(), before: time });

    for item in [user, group] {
        let error = apply_iam_replication_item(&auth, &ctx, item).await.unwrap_err();
        let error = error.downcast_ref::<SRError>().expect("site replication error");
        assert_eq!(error.code, ERR_INTERNAL_ERROR);
        assert_eq!(error.cause.downcast_ref::<PeerError>(), Some(&PeerError::ServerNotInitialized));
    }
}

#[tokio::test]
async fn policy_dispatch_accepts_a_deletion_and_parses_supplied_snapshots() {
    let app = iam_without_storage();
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();
    let mut item = replication_item(admin_types::SRIAM_ITEM_POLICY, Timestamp::from_secs_nanos(10, 0));
    item.name = "readonly".into();
    apply_iam_replication_item(&auth, &ctx, item.clone()).await.unwrap();

    item.policy = br#"{"Version":"2012-10-17","Statement":[]}"#.to_vec();
    apply_iam_replication_item(&auth, &ctx, item.clone()).await.unwrap();
    item.policy = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::catalog"]}]}"#.to_vec();
    apply_iam_replication_item(&auth, &ctx, item.clone()).await.unwrap();

    item.policy = b" ".to_vec();
    let error = apply_iam_replication_item(&auth, &ctx, item).await.unwrap_err();
    assert!(error.to_string().contains("policy must be a JSON object"), "{error:#}");
}

#[tokio::test]
async fn peer_revisions_enforces_batch_shape_before_consulting_local_state() {
    let app = iam_without_storage();
    let ctx = Ctx::background();
    let item = replication_item(admin_types::SRIAM_ITEM_POLICY, Timestamp::from_secs_nanos(10, 0));
    for (version, len) in [
        (IAM_REVISION_PROTOCOL + 1, 1),
        (IAM_REVISION_PROTOCOL, 0),
        (IAM_REVISION_PROTOCOL, MAX_IAM_REVISION_BATCH + 1),
    ] {
        let batch = IamRevisionBatch { version, items: vec![item.clone(); len] };
        let json = serde_json::to_vec(&batch).unwrap();
        assert_invalid_request(peer_iam_revisions_of(app, &ctx, &json).await.unwrap_err());
    }

    let batch = IamRevisionBatch { version: IAM_REVISION_PROTOCOL, items: vec![item; MAX_IAM_REVISION_BATCH] };
    let json = serde_json::to_vec(&batch).unwrap();
    for request in [b"".as_slice(), json.as_slice()] {
        let error = peer_iam_revisions_of(app, &ctx, request).await.unwrap_err();
        assert_eq!(error.to_string(), "IAM is not initialized");
    }
}

#[tokio::test]
async fn item_builder_preserves_payloads_that_do_not_need_revision_annotation() {
    let app = iam_without_storage();
    let auth = AuthCtx::of(app);
    let store = Arc::new(IAMStoreSys {
        iam_storage_api: Arc::new(IAMObjectStore {
            iam_cache: Arc::new(parking_lot::RwLock::new(new_iam_cache())),
            index: Arc::new(IamRevisionIndex::default()),
            obj_api: None,
            slow_load_after: std::time::Duration::ZERO,
            users_sys_type: SRV_USERS_SYS_TYPE.get().to_owned(),
            auth,
        }),
        write_mu: Arc::new(tokio::sync::Mutex::new(())),
        group: None,
        policy: None,
        auth,
    });
    let time = Timestamp::from_secs_nanos(10, 0);
    let mut policy = replication_item(admin_types::SRIAM_ITEM_POLICY, time.clone()).sriam_item;
    policy.name = "readonly".into();
    let mut service = replication_item(admin_types::SRIAM_ITEM_SVC_ACC, time.clone()).sriam_item;
    service.svc_acc_change = Some(admin_types::SRSvcAccChange::default());
    let mut group = replication_item(admin_types::SRIAM_ITEM_GROUP_INFO, time).sriam_item;
    group.group_info = Some(admin_types::SRGroupInfo {
        update_req: admin_types::GroupAddRemove {
            group: "readers".into(),
            members: vec!["member-a".into()],
            is_remove: true,
            ..Default::default()
        },
    });
    let ctx = Ctx::background();

    for item in [policy, service, group] {
        let (replicated, result) = ReplicationItemBuilder::new(&ctx, store.clone(), &item).build().await;
        result.unwrap();
        assert_eq!(replicated.sriam_item, item);
        assert!(!replicated.group_snapshot);
        assert!(replicated.group_grants.is_empty());
        assert!(replicated.user_revocation.is_none());
        assert!(replicated.group_revocation.is_none());
        assert!(replicated.revoked_before.is_zero());
        assert!(replicated.sts_expires_at.is_zero());
    }
}

#[tokio::test]
async fn the_site_replication_handlers_of_this_node_apply_carried_items_as_they_are() {
    let app = iam_without_storage();
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();
    let time = Timestamp::from_secs_nanos(10, 0);

    let mut service = replication_item(admin_types::SRIAM_ITEM_SVC_ACC, time.clone());
    service.svc_acc_change = Some(admin_types::SRSvcAccChange {
        delete: Some(admin_types::SRSvcAccDelete { access_key: "report-service".into() }),
        ..Default::default()
    });
    let mut mapping = replication_item(admin_types::SRIAM_ITEM_POLICY_MAPPING, time.clone());
    mapping.policy_mapping = Some(admin_types::SRPolicyMapping {
        user_or_group: "report-reader".into(), policy: "readonly".into(), ..Default::default()
    });
    let mut token = replication_item(admin_types::SRIAM_ITEM_STS_ACC, time.clone());
    token.sts_credential = Some(admin_types::SRSTSCredential {
        access_key: "session-a".into(), parent_user: "report-reader".into(), ..Default::default()
    });
    let mut user = replication_item(admin_types::SRIAM_ITEM_IAM_USER, time.clone());
    user.iam_user = Some(admin_types::SRIAMUser { access_key: "report-reader".into(), is_delete_req: true, ..Default::default() });

    for item in [service, mapping, token, user] {
        apply_iam_replication_item(&auth, &ctx, item).await.unwrap();
    }
}

#[tokio::test]
async fn a_token_name_that_is_not_a_plain_key_is_refused() {
    let auth = AuthCtx::of(iam_without_storage());
    let ctx = Ctx::background();
    let time = Timestamp::from_secs_nanos(10, 0);

    for name in ["uid=reader/ou=people", "reader\\ou=people"] {
        let mut item = replication_item(IAM_STS_DELETE_TYPE, time.clone());
        item.name = name.to_owned();
        assert_invalid_request(apply_iam_replication_item(&auth, &ctx, item).await.unwrap_err());
    }
}

#[tokio::test]
async fn a_user_revocation_without_a_user_name_is_refused() {
    let mut item = replication_item(IAM_USER_BOUNDARY_TYPE, Timestamp::from_secs_nanos(10, 0));
    item.user_revocation = Some(IamUserBoundary { user: String::new(), before: Timestamp::from_secs_nanos(10, 0) });

    assert_invalid_request(apply_iam_replication_item(&AuthCtx::of(iam_without_storage()), &Ctx::background(), item).await.unwrap_err());
}
