use super::administration_tests::add_reader;
use super::test_support::{app_with_memory_iam, iam_over_client, outage_client, stored_client, stored_iam_for};
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn group_change(group: &str, remove: bool) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_GROUP_INFO.to_owned(),
        group_info: Some(admin_types::SRGroupInfo {
            update_req: admin_types::GroupAddRemove {
                group: group.to_owned(), is_remove: remove, ..Default::default()
            },
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_service_account_edit_replicates_the_latest_whole_record() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let options = NewServiceAccountOpts {
        access_key: "report-service".into(),
        secret_key: "unit-report-service-key".into(),
        ..Default::default()
    };
    let (_, created_at) = iam.new_service_account(&ctx, "report-reader", Vec::new(), options).await.unwrap();
    let edit = UpdateServiceAccountOpts { name: "auditor".into(), description: "runs daily reports".into(), ..Default::default() };
    let updated_at = iam.update_service_account(&ctx, "report-service", edit).await.unwrap();
    let item = service_account_edit("report-service", created_at);
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    result.unwrap();
    assert_eq!(built.updated_at, updated_at);
    let snapshot = built.svc_acc_change.as_ref().unwrap().create.as_ref().unwrap();
    assert_eq!(snapshot.name, "auditor");
    assert_eq!(snapshot.description, "runs daily reports");
    assert_eq!(snapshot.parent, "report-reader");
    assert_eq!(snapshot.secret_key, "unit-report-service-key");

    let original_create = admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_SVC_ACC.into(),
        updated_at: created_at,
        svc_acc_change: Some(admin_types::SRSvcAccChange {
            create: Some(admin_types::SRSvcAccCreate {
                access_key: "report-service".into(), ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &original_create).build().await;
    result.unwrap();
    assert_eq!(built.updated_at, updated_at);
    let snapshot = built.svc_acc_change.as_ref().unwrap().create.as_ref().unwrap();
    assert_eq!(snapshot.description, "runs daily reports");

    iam.delete_service_account(&ctx, "report-service", false).await.unwrap();
    let (_, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamRevisionError::StaleUpdate));

    let deletion = admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_SVC_ACC.into(),
        svc_acc_change: Some(admin_types::SRSvcAccChange {
            delete: Some(admin_types::SRSvcAccDelete { access_key: "report-service".into() }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &deletion).build().await;
    result.unwrap();
    let change = built.svc_acc_change.as_ref().unwrap();
    assert!(change.create.is_none());
    assert_eq!(change.delete.as_ref().unwrap().access_key, "report-service");
}

fn service_account_edit(access_key: &str, updated_at: Timestamp) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_SVC_ACC.to_owned(),
        updated_at,
        svc_acc_change: Some(admin_types::SRSvcAccChange {
            update: Some(admin_types::SRSvcAccUpdate { access_key: access_key.to_owned(), ..Default::default() }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_service_account_with_an_unreadable_record_or_token_is_not_replicated() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let key = "report-service";
    let options = NewServiceAccountOpts { access_key: key.into(), secret_key: "unit-report-service-key".into(), ..Default::default() };
    let (_, time) = iam.new_service_account(&ctx, "report-reader", Vec::new(), options).await.unwrap();
    let item = service_account_edit(key, time);
    let path = get_user_identity_path(key, SVC_USER);
    let client = stored_client(&iam);
    let original = client.get(&path).await.unwrap().unwrap();

    client.put(&path, b"{", None).await.unwrap();
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    assert!(result.unwrap_err().downcast_ref::<serde_json::Error>().is_some());
    assert!(built.svc_acc_change.as_ref().unwrap().create.is_none());

    let mut record: UserIdentity = serde_json::from_slice(&original).unwrap();
    record.credentials.session_token.truncate(12);
    client.put(&path, &serde_json::to_vec(&record).unwrap(), None).await.unwrap();
    let expected = extract_jwt_claims(&iam.auth, &record).err().unwrap();
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    assert_eq!(result.unwrap_err().to_string(), expected.to_string());
    assert!(built.svc_acc_change.as_ref().unwrap().create.is_none());
}

#[tokio::test]
async fn an_expired_credential_from_a_peer_does_not_produce_a_new_service_account_snapshot() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let source_time = Timestamp::now() - Duration::from_secs(7_200);
    let peer = with_iam_replication_time(&ctx, source_time);
    let options = NewServiceAccountOpts {
        access_key: "report-service".into(),
        secret_key: "unit-report-service-key".into(),
        expiration: Some(source_time + Duration::from_secs(3_600)),
        ..Default::default()
    };
    let (credential, at) = iam.new_service_account(&peer, "report-reader", Vec::new(), options).await.unwrap();
    assert!(credential.is_expired());
    let item = service_account_edit(&credential.access_key, at);
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamRevisionError::StaleUpdate));
    assert!(built.svc_acc_change.as_ref().unwrap().create.is_none());
}

#[tokio::test]
async fn a_group_snapshot_includes_the_persisted_grants_and_current_status() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let group = "readers";
    let grant = iam.add_users_to_group(&ctx, group, vec!["report-reader".into()]).await.unwrap();
    let change = iam.set_group_status(&ctx, group, false).await.unwrap();
    let item = group_change(group, false);
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    result.unwrap();
    assert!(built.group_snapshot);
    assert_eq!(built.updated_at, change);
    assert_eq!(built.group_grants["report-reader"], grant);
    let group = &built.group_info.as_ref().unwrap().update_req;
    assert_eq!(group.members, ["report-reader"]);
    assert_eq!(group.status.to_string(), STATUS_DISABLED);
}

#[tokio::test]
async fn removing_one_group_member_preserves_the_delta_and_other_members() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let reviewer = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-report-reviewer-key".into(), status: admin_types::ACCOUNT_ENABLED, ..Default::default()
    };
    iam.create_user(&ctx, "report-reviewer", reviewer).await.unwrap();
    let group = "readers";
    iam.add_users_to_group(&ctx, group, vec!["report-reader".into(), "report-reviewer".into()]).await.unwrap();
    let remaining = vec!["report-reader".to_string()];
    let removed = vec!["report-reviewer".to_string()];
    let (at, result) = iam.remove_users_from_group(&ctx, group, removed.clone()).await;
    result.unwrap();

    let mut item = group_change(group, true);
    item.updated_at = at;
    item.group_info.as_mut().unwrap().update_req.members = removed.clone();
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    result.unwrap();
    assert!(!built.group_snapshot);
    assert!(built.group_revocation.is_none());
    assert_eq!(built.updated_at, at);
    assert_eq!(built.group_info.as_ref().unwrap().update_req.members, removed);
    assert_eq!(iam.get_group_description(group).await.unwrap().members, remaining);
}

#[tokio::test]
async fn a_delayed_group_deletion_replicates_the_retained_boundary_of_the_recreated_group() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let name = "readers";
    iam.add_users_to_group(&ctx, name, Vec::new()).await.unwrap();
    let (deleted, result) = iam.remove_users_from_group(&ctx, name, Vec::new()).await;
    result.unwrap();
    let original = group_change(name, false);
    let (_, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &original).build().await;
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamRevisionError::StaleUpdate));

    let deletion = group_change(name, true);
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &deletion).build().await;
    result.unwrap();
    assert_eq!(built.type_, admin_types::SRIAM_ITEM_GROUP_INFO);
    assert!(built.group_info.as_ref().unwrap().update_req.is_remove);
    assert!(built.group_revocation.is_none());

    iam.add_users_to_group(&ctx, name, Vec::new()).await.unwrap();
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &deletion).build().await;
    result.unwrap();
    assert_eq!(built.type_, IAM_GROUP_BOUNDARY_TYPE);
    assert!(built.group_info.is_none());
    let boundary = built.group_revocation.unwrap();
    assert_eq!(boundary.group, name);
    assert_eq!(boundary.before, deleted);
}

#[tokio::test]
async fn a_recreated_user_sends_the_old_revocation_without_resending_an_obsolete_create() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let created = iam.identity_record("report-reader").unwrap().0.updated_at;
    iam.delete_user(&ctx, "report-reader", false).await.unwrap();
    let boundary = iam.store().revision_index().get(&get_user_identity_path("report-reader", REG_USER)).revoked_before;
    let mut item = iam_user_change("report-reader", true, boundary);
    let (deleted, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    result.unwrap();
    assert_eq!(deleted.type_, admin_types::SRIAM_ITEM_IAM_USER);
    assert!(deleted.iam_user.as_ref().unwrap().is_delete_req);
    assert!(deleted.user_revocation.is_none());
    let obsolete = iam_user_change("report-reader", false, created);
    let (_, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &obsolete).build().await;
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamRevisionError::StaleUpdate));

    add_reader(&iam, &ctx).await;
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    result.unwrap();
    assert_eq!(built.type_, IAM_USER_BOUNDARY_TYPE);
    assert!(built.iam_user.is_none());
    assert_eq!(built.user_revocation.unwrap().before, boundary);

    item = iam_user_change("report-reader", false, created);
    let (_, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamRevisionError::StaleUpdate));

    let recreated = iam.identity_record("report-reader").unwrap().0.updated_at;
    let upsert = iam_user_change("report-reader", false, recreated);
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &upsert).build().await;
    result.unwrap();
    assert_eq!(built.updated_at, recreated);
    assert_eq!(built.revoked_before, boundary);
    assert!(built.iam_user.is_some());
}

fn iam_user_change(key: &str, delete: bool, updated_at: Timestamp) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_IAM_USER.to_owned(),
        updated_at,
        iam_user: Some(admin_types::SRIAMUser { access_key: key.to_owned(), is_delete_req: delete, ..Default::default() }),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_temporary_key_revocation_preserves_its_retention_in_the_replication_message() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let key = "expired-on-peer";
    let expires_at = Timestamp::now() + Duration::from_secs(600);
    let prior = iam.store().iam_revision_status();
    iam.store().revoke_temp_user(&ctx, key, expires_at).await.unwrap();
    let item = admin_types::SRIAMItem { type_: IAM_STS_DELETE_TYPE.into(), name: key.into(), ..Default::default() };
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    result.unwrap();
    assert_eq!(&built.name, key);
    assert_eq!(built.sts_expires_at, expires_at);
    let status = iam.store().iam_revision_status();
    assert_eq!(status.version, IAM_REVISION_PROTOCOL);
    assert_eq!(prior.node, status.node);
    assert_eq!(prior.instance, status.instance);
    assert_ne!(prior.digest, status.digest);
}

fn peer_revocation_batch(boundary: Timestamp) -> IamRevisionBatch {
    let user = IamReplicationItem {
        sriam_item: admin_types::SRIAMItem { type_: IAM_USER_BOUNDARY_TYPE.into(), ..Default::default() },
        user_revocation: Some(IamUserBoundary { user: "report-reader".into(), before: boundary }),
        ..Default::default()
    };
    let group = IamReplicationItem {
        sriam_item: admin_types::SRIAMItem { type_: IAM_GROUP_BOUNDARY_TYPE.into(), ..Default::default() },
        group_revocation: Some(IamGroupBoundary { group: "readers".into(), before: boundary }),
        ..Default::default()
    };
    let sts = IamReplicationItem {
        sriam_item: admin_types::SRIAMItem {
            type_: IAM_STS_DELETE_TYPE.into(), name: "departed-sts".into(), updated_at: boundary, ..Default::default()
        },
        sts_expires_at: boundary + Duration::from_secs(600),
        ..Default::default()
    };
    IamRevisionBatch { version: IAM_REVISION_PROTOCOL, items: vec![user, group, sts], ..Default::default() }
}

#[tokio::test]
async fn an_inbound_replication_batch_applies_user_group_and_token_revocations() {
    let (app, iam) = app_with_memory_iam().await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    iam.add_users_to_group(&ctx, "readers", vec!["report-reader".into()]).await.unwrap();
    let boundary = Timestamp::now() + Duration::from_secs(1);
    let bytes = serde_json::to_vec(&peer_revocation_batch(boundary)).unwrap();
    let receiver: &dyn IamRevisionProtocol = &*iam;
    let old = receiver.peer_iam_revisions(app, &ctx, &[]).await.unwrap();
    let reply = receiver.peer_iam_revisions(app, &ctx, &bytes).await.unwrap();
    assert_eq!(reply.version, IAM_REVISION_PROTOCOL);
    assert!(reply.errors.is_empty(), "{:?}", reply.errors);
    assert_ne!(old.digest, reply.digest);
    assert!(!iam.identity_record("report-reader").unwrap().1);
    assert!(s3lite_errkit::has(&iam.get_group_description("readers").await.unwrap_err(), &IamError::NoSuchGroup));
    let key = get_user_identity_path("departed-sts", STS_USER);
    let record = iam.store().revision_index().get(&key);
    assert!(record.deleted);
    assert_eq!(record.expires_at, boundary + Duration::from_secs(600));
}

#[tokio::test]
async fn an_inbound_batch_reports_an_unreadable_revision_and_applies_the_next_one() {
    let (app, iam) = app_with_memory_iam().await;
    let ctx = Ctx::background();
    let corrupt = get_user_identity_path("unreadable-session", STS_USER);
    stored_client(&iam).put(&corrupt, b"{", None).await.unwrap();
    let deleted_at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let item = |key: &str| IamReplicationItem {
        sriam_item: admin_types::SRIAMItem {
            type_: IAM_STS_DELETE_TYPE.into(), name: key.into(), updated_at: deleted_at, ..Default::default()
        },
        ..Default::default()
    };
    let batch = IamRevisionBatch {
        version: IAM_REVISION_PROTOCOL,
        items: vec![item("unreadable-session"), item("retired-session")],
        ..Default::default()
    };
    let json = serde_json::to_vec(&batch).unwrap();

    let reply = peer_iam_revisions_of(app, &ctx, &json).await.unwrap();
    assert_eq!(reply.errors.len(), 1);
    assert!(reply.errors[0].starts_with(&format!("item 0 ({IAM_STS_DELETE_TYPE}): ")));
    let store = app.iam.store();
    assert!(!store.revision_index().get(&corrupt).deleted);
    let revision = store.revision_index().get(&get_user_identity_path("retired-session", STS_USER));
    assert!(revision.deleted);
    assert_eq!(revision.updated_at, deleted_at);
}

#[tokio::test]
async fn a_group_payload_under_another_item_kind_gets_no_revision_annotation() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    iam.add_users_to_group(&ctx, "readers", Vec::new()).await.unwrap();
    let item = admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.to_owned(),
        updated_at: Timestamp::from_secs_nanos(1_700_000_010, 0),
        group_info: Some(admin_types::SRGroupInfo {
            update_req: admin_types::GroupAddRemove { group: "readers".into(), is_remove: true, ..Default::default() },
        }),
        ..Default::default()
    };
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    result.unwrap();
    assert_eq!(built.type_, admin_types::SRIAM_ITEM_POLICY_MAPPING);
    assert!(!built.group_snapshot);
    assert!(built.group_revocation.is_none());
    assert!(built.group_info.is_some());
}

#[tokio::test]
async fn removing_a_live_group_without_members_stays_a_group_removal() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    iam.add_users_to_group(&ctx, "readers", Vec::new()).await.unwrap();
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &group_change("readers", true)).build().await;
    result.unwrap();
    assert_eq!(built.type_, admin_types::SRIAM_ITEM_GROUP_INFO);
    assert!(built.group_info.as_ref().unwrap().update_req.is_remove);
    assert!(built.group_revocation.is_none());
    assert!(built.revoked_before.is_zero());
}

#[tokio::test]
async fn deleting_a_live_user_stays_a_user_deletion() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let item = iam_user_change("report-reader", true, Timestamp::now());
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    result.unwrap();
    assert_eq!(built.type_, admin_types::SRIAM_ITEM_IAM_USER);
    assert!(built.iam_user.as_ref().unwrap().is_delete_req);
    assert!(built.user_revocation.is_none());
    assert!(built.revoked_before.is_zero());
}

#[tokio::test]
async fn a_service_account_that_was_never_stored_is_not_replicated() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let item = service_account_edit("never-created", Timestamp::from_secs_nanos(1_700_000_010, 0));
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamRevisionError::StaleUpdate));
    assert!(built.svc_acc_change.as_ref().unwrap().create.is_none());
    assert!(built.svc_acc_change.as_ref().unwrap().update.as_ref().unwrap().access_key == "never-created");
}

#[tokio::test]
async fn an_expired_service_account_that_reclamation_could_not_reach_is_not_replicated() {
    let (client, outage) = outage_client();
    let iam = iam_over_client(client.clone(), SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let key = "report-service";
    let options = NewServiceAccountOpts { access_key: key.into(), secret_key: "unit-report-service-key".into(), ..Default::default() };
    let (_, at) = iam.new_service_account(&ctx, "report-reader", Vec::new(), options).await.unwrap();
    let path = get_user_identity_path(key, SVC_USER);
    let mut record: UserIdentity = serde_json::from_slice(&client.get(&path).await.unwrap().unwrap()).unwrap();
    record.credentials.expiration = Timestamp::now() - Duration::from_secs(60);
    client.put(&path, &serde_json::to_vec(&record).unwrap(), None).await.unwrap();
    outage.refusing.store(true, Ordering::Relaxed);

    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &service_account_edit(key, at)).build().await;
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamRevisionError::StaleUpdate));
    assert!(built.svc_acc_change.as_ref().unwrap().create.is_none());
    assert_eq!(built.updated_at, at);
}


// The directory answers a read with its own failure, which the IAM store reports as an endpoint problem.
fn assert_outage(error: anyhow::Error) {
    let text = error.to_string();
    assert!(text.contains("etcd read unavailable"), "the read outage is what stopped the builder: {text}");
}

#[tokio::test]
async fn a_token_revocation_whose_record_the_directory_cannot_read_is_not_replicated() {
    let (client, outage) = outage_client();
    let iam = iam_over_client(client, SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let key = "departed-session";
    iam.store().revoke_temp_user(&ctx, key, Timestamp::now() + Duration::from_secs(600)).await.unwrap();
    outage.refusing_reads.store(true, Ordering::Relaxed);

    let item = admin_types::SRIAMItem { type_: IAM_STS_DELETE_TYPE.into(), name: key.into(), ..Default::default() };
    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &item).build().await;
    assert_outage(result.unwrap_err());
    assert_eq!(&built.name, key);
    assert!(built.sts_expires_at.is_zero(), "no retention is claimed for a token whose record could not be read");
}

#[tokio::test]
async fn a_group_whose_record_the_directory_cannot_read_is_neither_snapshotted_nor_revoked() {
    let (client, outage) = outage_client();
    let iam = iam_over_client(client, SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    iam.add_users_to_group(&ctx, "readers", Vec::new()).await.unwrap();
    outage.refusing_reads.store(true, Ordering::Relaxed);

    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &group_change("readers", false)).build().await;
    assert_outage(result.unwrap_err());
    assert!(built.group_snapshot, "the item was already marked a snapshot before its record was read");
    assert!(built.group_info.is_some());
    assert!(built.group_grants.is_empty());

    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &group_change("readers", true)).build().await;
    assert_outage(result.unwrap_err());
    assert_eq!(built.type_, admin_types::SRIAM_ITEM_GROUP_INFO, "a removal is not turned into a boundary without the stored revision");
    assert!(built.group_revocation.is_none());
}

#[tokio::test]
async fn a_user_change_whose_revision_the_directory_cannot_read_is_not_replicated() {
    let (client, outage) = outage_client();
    let iam = iam_over_client(client, SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    outage.refusing_reads.store(true, Ordering::Relaxed);

    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &iam_user_change("report-reader", false, Timestamp::now())).build().await;
    assert_outage(result.unwrap_err());
    assert!(built.iam_user.is_some());
    assert!(built.revoked_before.is_zero(), "no revocation boundary is claimed without the stored revision");
}

#[tokio::test]
async fn a_service_account_whose_embedded_policy_is_no_policy_is_not_replicated() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let key = "report-service";
    // A snapshot imported from a peer carries the encoded session policy of the
    // other site as a claim, so a stored account can hold a policy this site
    // cannot read: the token is readable, the policy inside it is not.
    let claims = serde_json::Map::from_iter([(crate::pkg::policy::SESSION_POLICY_NAME.to_string(), serde_json::json!("bm90IGEgcG9saWN5"))]);
    let options = NewServiceAccountOpts {
        access_key: key.into(),
        secret_key: "unit-report-service-key".into(),
        preserve_empty_embedded_policy: true,
        claims,
        ..Default::default()
    };
    let (_, at) = iam.new_service_account(&ctx, "report-reader", Vec::new(), options).await.unwrap();

    let (built, result) = ReplicationItemBuilder::new(&ctx, iam.store(), &service_account_edit(key, at)).build().await;
    let error = result.unwrap_err();
    let unreadable = crate::pkg::policy::parse_config(&mut std::io::Cursor::new(b"not a policy".to_vec())).err().unwrap();
    assert_eq!(error.to_string(), unreadable.to_string(), "the builder stopped on the unreadable embedded policy of the stored token");
    assert!(built.svc_acc_change.as_ref().unwrap().create.is_none(), "no snapshot is claimed for an account whose policy cannot be read");
    assert_eq!(built.updated_at, at);
}

#[tokio::test]
async fn a_peer_batch_that_is_no_json_is_refused_before_any_item_is_applied() {
    let (app, _iam) = app_with_memory_iam().await;
    let ctx = Ctx::background();
    let error = peer_iam_revisions_of(app, &ctx, b"not json").await.unwrap_err();
    let site_error = error.downcast_ref::<SRError>().expect("a site replication error names the peer as the caller");
    assert_eq!(site_error.code, ERR_SITE_REPLICATION_INVALID_REQUEST);
}
