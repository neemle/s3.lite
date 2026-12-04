//! The edges of the bucket and IAM changes a site makes in response to a peer: the DNS record of a deleted bucket, a bucket the
//! peer made first, object lock stamps, replication without the site replicator account, and the IAM items that are
//! deletions, stale, or fail.
use super::world_tests::peer::Call;
use super::world_tests::*;
use crate::admin_types;
use s3lite_iam::IamStoreSlots as _;
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + secs, 0)
}

fn operation(bucket: &str, op: admin_types::BktOp) -> pb::BucketOpRequest {
    pb::BucketOpRequest { bucket: bucket.into(), operation: op.to_string(), ..Default::default() }
}

fn user_deletion(access_key: &str) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_IAM_USER.into(), iam_user: Some(admin_types::SRIAMUser { access_key: access_key.into(), is_delete_req: true, user_req: None }), updated_at: Timestamp::now(), ..Default::default() }
}

fn iam_items_sent(peer: &super::world_tests::peer::PeerState) -> Vec<admin_types::SRIAMItem> {
    peer.iam_items()
}

#[tokio::test]
async fn the_dns_record_of_a_deleted_bucket_goes_first_and_comes_back_when_the_bucket_stays() {
    let (world, _peer) = world_with_peer().await;
    let dns = world.install_dns();
    world.objects.add_bucket("photos", at(0));
    world.site.peer_bucket_delete_handler("photos", crate::DeleteBucketOptions::default()).await.unwrap();
    assert_eq!(dns.deletes.lock().clone(), vec!["photos".to_string()]);
    assert!(!world.objects.buckets.lock().unwrap().contains_key("photos") && dns.puts.lock().is_empty());

    // the record cannot be removed: the bucket is left alone
    world.objects.add_bucket("logs", at(0));
    dns.refuse("delete");
    let error = world.site.peer_bucket_delete_handler("logs", crate::DeleteBucketOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("refused to delete logs"), "{error}");
    assert!(world.objects.buckets.lock().unwrap().contains_key("logs"));

    // the layer refuses the deletion: the record is put back, and when that fails too the deletion still reports its own error
    let dns = world.install_dns();
    world.objects.fail("delete_bucket");
    let error = world.site.peer_bucket_delete_handler("logs", crate::DeleteBucketOptions::default()).await.unwrap_err();
    assert!(!error.to_string().contains("DNS"), "{error}");
    assert_eq!(dns.puts.lock().clone(), vec!["logs".to_string()], "the record is restored");
    dns.refuse("put");
    world.site.peer_bucket_delete_handler("logs", crate::DeleteBucketOptions::default()).await.unwrap_err();
    assert_eq!(dns.puts.lock().len(), 2, "the restore was tried again and its failure was only logged");
}

#[tokio::test]
async fn a_bucket_made_first_by_the_peer_is_taken_as_it_is_and_a_lock_failure_is_reported() {
    let (world, _peer) = world_with_peer().await;
    world.objects.fail("bucket_already_exists");
    world.site.peer_bucket_op(&world.layer, &operation("photos", admin_types::MAKE_WITH_VERSIONING_BKT_OP)).await.unwrap();
    assert!(world.meta.metadata.lock().unwrap().get("photos").is_some_and(|metadata| !metadata.versioning_config_xml.is_empty()), "versioning is enabled on the bucket that was there");
    world.objects.heal("bucket_already_exists");

    world.objects.fail("lock");
    assert!(world.site.peer_bucket_op(&world.layer, &operation("logs", admin_types::MAKE_WITH_VERSIONING_BKT_OP)).await.is_err());
}

#[tokio::test]
async fn object_lock_is_stamped_with_the_creation_of_a_bucket_whose_lock_never_had_a_time() {
    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(0));
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = at(0);
    metadata.object_lock_config_updated_at = Timestamp::default();
    world.store_bucket_file(&metadata);
    let make = pb::BucketOpRequest { lock_enabled: true, ..operation("photos", admin_types::MAKE_WITH_VERSIONING_BKT_OP) };
    world.site.peer_bucket_op(&world.layer, &make).await.unwrap();
    let stored = world.meta.metadata.lock().unwrap().get("photos").cloned().unwrap();
    assert!(!stored.object_lock_config_xml.is_empty());
    assert_eq!(stored.object_lock_config_updated_at, stored.created, "the lock is as old as the bucket");
}

#[tokio::test]
async fn replication_cannot_be_configured_without_the_account_of_the_site_replicator() {
    let world = World::new().await;
    // the setup is stored, but the account the sites call each other with was never made
    let state = crate::SrState {
        name: "London".into(),
        peers: [(LOCAL_ID.to_string(), admin_types::PeerInfo { deployment_id: LOCAL_ID.into(), name: "London".into(), endpoint: "https://london.example".into(), ..Default::default() }), ("west".to_string(), admin_types::PeerInfo { deployment_id: "west".into(), name: "Dublin".into(), endpoint: "https://dublin.example".into(), ..Default::default() })].into_iter().collect(),
        service_account_access_key: crate::SITE_REPLICATOR_SVC_ACC.into(),
        updated_at: at(0),
    };
    world.site.save_to_disk(state).await.unwrap();
    world.objects.add_bucket("photos", at(0));
    let error = world.site.peer_bucket_op(&world.layer, &operation("photos", admin_types::CONFIGURE_REPL_BKT_OP)).await.unwrap_err();
    assert!(!error.to_string().is_empty());
    assert!(world.targets.set_calls().is_empty(), "no target is set without the account");
}

#[tokio::test]
async fn a_deletion_item_carries_the_time_of_its_revision_and_a_live_identity_is_not_deleted_on_the_peers() {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    let ctx = Ctx::background();

    // alice is live: a stale deletion is not sent
    world.site.iam_change_hook(user_deletion("alice")).await.unwrap();
    assert!(iam_items_sent(&peer).is_empty(), "{:?}", iam_items_sent(&peer));
    // nor is the deletion of a policy that exists again
    let policy_deletion = admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: "readers".into(), updated_at: Timestamp::now(), ..Default::default() };
    world.site.iam_change_hook(policy_deletion).await.unwrap();
    assert!(iam_items_sent(&peer).is_empty());

    // bob was deleted: the peer is told, with the time the deletion was recorded
    let bob = admin_types::AddOrUpdateUserReq { secret_key: "bob-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() };
    world.iam.create_user(&ctx, "bob", bob.clone()).await.unwrap();
    world.iam.delete_user(&ctx, "bob", false).await.unwrap();
    let mut stale = user_deletion("bob");
    stale.updated_at = at(0);
    world.site.iam_change_hook(stale).await.unwrap();
    let sent = iam_items_sent(&peer);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].iam_user.as_ref().map(|user| (user.access_key.as_str(), user.is_delete_req)), Some(("bob", true)));
    assert!(sent[0].updated_at > at(0), "the item carries the time of the recorded deletion");

    // bob is made again: what is sent is the time before which his earlier sessions are revoked
    world.iam.create_user(&ctx, "bob", bob).await.unwrap();
    world.site.iam_change_hook(user_deletion("bob")).await.unwrap();
    assert!(iam_items_sent(&peer).len() >= 2, "the revocation reaches the peer");
}

#[tokio::test]
async fn an_item_that_is_obsolete_is_dropped_and_one_that_cannot_be_built_fails() {
    let (world, peer) = world_with_peer().await;
    // a service account that is gone by the time it is sent
    let gone = admin_types::SRSvcAccChange { create: Some(admin_types::SRSvcAccCreate { parent: "bob".into(), access_key: "gone-svc".into(), secret_key: "gone-svc-secret-key".into(), status: "on".into(), ..Default::default() }), ..Default::default() };
    let item = admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_SVC_ACC.into(), svc_acc_change: Some(gone), updated_at: Timestamp::now(), ..Default::default() };
    world.site.iam_change_hook(item).await.unwrap();
    assert!(peer.iam_items().is_empty());

    // a group that has no record cannot be sent
    let group = admin_types::SRGroupInfo { update_req: admin_types::GroupAddRemove { group: "ghosts".into(), members: vec!["bob".into()], status: admin_types::GROUP_ENABLED, is_remove: false } };
    let item = admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_GROUP_INFO.into(), group_info: Some(group), updated_at: Timestamp::now(), ..Default::default() };
    assert!(world.site.iam_change_hook(item).await.is_err());
    assert!(!peer.calls().iter().any(|call| matches!(call, Call::Revisions(items) if !items.is_empty())));
}

#[tokio::test]
async fn a_policy_a_peer_sends_is_ignored_when_it_is_older_and_one_the_drives_refuse_is_a_failure() {
    let (world, _peer) = world_with_peer().await;
    let ctx = Ctx::background();
    world.iam.set_policy(&ctx, "readers", reader_policy()).await.unwrap();
    // an older policy does not replace the newer one stored here
    let other = crate::pkg::policy::parse_config(&br#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#[..]).unwrap();
    world.site.peer_add_policy_handler("readers", Some(other), at(0)).await.unwrap();
    let stored = serde_json::to_value(&world.site.deps().iam.store().get_policy_doc("readers").unwrap().policy).unwrap();
    assert_eq!(stored, serde_json::to_value(reader_policy()).unwrap());

    // a missing policy is already deleted; a policy the drives cannot take is a failure that reaches the peer
    let later = Timestamp::now() + chrono::Duration::hours(1);
    world.site.peer_add_policy_handler("nothing", None, later).await.unwrap();
    world.objects.fail("put");
    assert!(world.site.peer_add_policy_handler("writers", Some(reader_policy()), later).await.is_err());
    world.objects.heal("put");

    // a change that carries no time cannot be told stale: it is applied
    world.site.peer_add_policy_handler("auditors", Some(reader_policy()), Timestamp::default()).await.unwrap();
    assert!(world.site.deps().iam.store().get_policy_doc("auditors").is_ok());
}

#[tokio::test]
async fn an_item_for_a_peer_that_cannot_be_reached_is_an_error_and_nothing_is_sent_to_it() {
    use crate::RemoteTargetHealth as _;
    let (world, peer) = world_with_peer().await;
    let endpoint = url::Url::parse(&world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint).unwrap();
    world.targets.mark_offline(&endpoint);
    let item = admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: "readers".into(), policy: serde_json::to_vec(&reader_policy()).unwrap(), updated_at: Timestamp::now(), ..Default::default() };
    world.iam.set_policy(&Ctx::background(), "readers", reader_policy()).await.unwrap();
    let error = world.site.iam_change_hook(item).await.unwrap_err();
    assert!(error.to_string().contains("offline"), "{error}");
    assert!(peer.iam_items().is_empty());
}
