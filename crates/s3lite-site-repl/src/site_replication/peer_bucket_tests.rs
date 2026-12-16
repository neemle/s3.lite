//! The bucket changes a site applies when a peer sends them: configurations, bucket operations and IAM items of every kind.
use super::world_tests::*;
use crate::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, BUCKET_VERSIONING_CONFIG, OBJECT_LOCK_CONFIG, admin_types};
use base64::Engine as _;
use s3lite_ctx::Ctx;
use s3lite_iam::IamStoreSlots as _;
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + seconds, 0)
}

fn later() -> Timestamp {
    Timestamp::now() + chrono::Duration::hours(1)
}

fn encode(document: &[u8]) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(document))
}

fn bucket_item(kind: &str, bucket: &str) -> admin_types::SRBucketMeta {
    admin_types::SRBucketMeta { type_: kind.into(), bucket: bucket.into(), updated_at: at(10), ..Default::default() }
}

const BUCKET_POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;

fn policy_exists(world: &World, name: &str) -> bool {
    world.site.deps().iam.store().get_policy_doc(name).is_ok()
}

fn parsed_writes(world: &World) -> Vec<(String, Vec<u8>, Option<Timestamp>)> {
    world.meta.writes().into_iter().filter_map(|write| if let Write::Parsed { file, data, at, .. } = write { Some((file, data, at)) } else { None }).collect()
}

#[tokio::test]
async fn each_bucket_configuration_a_peer_sends_replaces_the_document_of_the_bucket() {
    let (world, _peer) = world_with_peer().await;
    let site = &world.site;
    let mut policy = bucket_item(admin_types::SR_BUCKET_META_TYPE_POLICY, "photos");
    policy.policy = BUCKET_POLICY.to_vec();
    let mut quota = bucket_item(admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG, "photos");
    quota.quota = br#"{"quota":1024,"quotatype":"hard"}"#.to_vec();
    let mut lock = bucket_item(admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG, "photos");
    lock.object_lock_config = encode(b"<ObjectLockConfiguration/>");
    let mut versioning = bucket_item(admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG, "photos");
    versioning.versioning = encode(b"<VersioningConfiguration/>");
    let mut tags = bucket_item(admin_types::SR_BUCKET_META_TYPE_TAGS, "photos");
    tags.tags = encode(b"<Tagging/>");
    let mut sse = bucket_item(admin_types::SR_BUCKET_META_TYPE_SSE_CONFIG, "photos");
    sse.sse_config = encode(b"<ServerSideEncryptionConfiguration/>");
    for item in [policy, quota, lock, versioning, tags, sse] {
        site.peer_replicate_bucket_item(item).await.unwrap();
    }
    let writes = parsed_writes(&world);
    let files: Vec<&str> = writes.iter().map(|(file, _, _)| file.as_str()).collect();
    assert_eq!(files, vec![BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, OBJECT_LOCK_CONFIG, BUCKET_VERSIONING_CONFIG, BUCKET_TAGGING_CONFIG, BUCKET_SSE_CONFIG]);
    assert!(writes.iter().all(|(_, _, source_time)| *source_time == Some(at(10))), "the time of the peer is kept");
    let stored_policy = serde_json::from_slice::<serde_json::Value>(&writes[0].1).unwrap();
    assert_eq!(stored_policy["Statement"][0]["Resource"], serde_json::json!(["arn:aws:s3:::photos/*"]), "the policy is stored in its canonical form: {stored_policy}");
    let stored_quota = serde_json::from_slice::<serde_json::Value>(&writes[1].1).unwrap();
    assert_eq!((stored_quota["quota"].clone(), stored_quota["quotatype"].clone()), (serde_json::json!(1024), serde_json::json!("hard")));
    assert_eq!((writes[2].1.clone(), writes[3].1.clone(), writes[4].1.clone()), (b"<ObjectLockConfiguration/>".to_vec(), b"<VersioningConfiguration/>".to_vec(), b"<Tagging/>".to_vec()));

    // a configuration a peer removed arrives without a document: the stored one is deleted
    world.meta.writes.lock().unwrap().clear();
    for kind in [admin_types::SR_BUCKET_META_TYPE_POLICY, admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG, admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG, admin_types::SR_BUCKET_META_TYPE_TAGS, admin_types::SR_BUCKET_META_TYPE_SSE_CONFIG] {
        site.peer_replicate_bucket_item(bucket_item(kind, "photos")).await.unwrap();
    }
    assert!(parsed_writes(&world).iter().all(|(_, data, _)| data.is_empty()), "an empty document replaces the stored one");
    assert_eq!(parsed_writes(&world).len(), 5);
}

#[tokio::test]
async fn a_bucket_configuration_that_cannot_be_applied_is_refused() {
    let (world, _peer) = world_with_peer().await;
    let site = &world.site;
    assert!(site.peer_replicate_bucket_item(bucket_item(admin_types::SR_BUCKET_META_TYPE_TAGS, "")).await.is_err(), "an item names a bucket");
    assert!(site.peer_replicate_iam_item(admin_types::SRIAMItem { type_: "nothing".into(), ..Default::default() }).await.is_err());

    let mut broken_policy = bucket_item(admin_types::SR_BUCKET_META_TYPE_POLICY, "photos");
    broken_policy.policy = b"{not a policy".to_vec();
    assert!(site.peer_replicate_bucket_item(broken_policy).await.is_err());
    let mut other_bucket_policy = bucket_item(admin_types::SR_BUCKET_META_TYPE_POLICY, "other");
    other_bucket_policy.policy = BUCKET_POLICY.to_vec();
    assert!(site.peer_replicate_bucket_item(other_bucket_policy).await.is_err(), "a policy about another bucket is refused");
    let mut blank = bucket_item(admin_types::SR_BUCKET_META_TYPE_POLICY, "photos");
    blank.policy = b"null".to_vec();
    site.peer_replicate_bucket_item(blank).await.unwrap();
    let mut broken_quota = bucket_item(admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG, "photos");
    broken_quota.quota = b"{not a quota".to_vec();
    assert!(site.peer_replicate_bucket_item(broken_quota).await.is_err());
    let mut undecodable = bucket_item(admin_types::SR_BUCKET_META_TYPE_TAGS, "photos");
    undecodable.tags = Some("%%% not base64".into());
    assert!(site.peer_replicate_bucket_item(undecodable).await.is_err());

    world.meta.refuse("parsed");
    let mut tags = bucket_item(admin_types::SR_BUCKET_META_TYPE_TAGS, "photos");
    tags.tags = encode(b"<Tagging/>");
    assert!(site.peer_replicate_bucket_item(tags).await.is_err(), "the failure of the store reaches the peer");
}

#[tokio::test]
async fn the_expiry_rules_a_peer_sends_replace_the_rules_unless_the_site_holds_newer_ones() {
    let (world, _peer) = world_with_peer().await;
    let site = &world.site;
    let rules = encode(b"<LifecycleConfiguration/>");
    let mut item = bucket_item(admin_types::SR_BUCKET_META_LC_CONFIG, "logs");
    item.expiry_lc_config = rules.clone();
    site.peer_replicate_bucket_item(item).await.unwrap();
    assert_eq!(world.meta.writes(), vec![Write::ExpiryRules { bucket: "logs".into(), rules: rules.clone(), at: at(10) }]);

    site.peer_replicate_bucket_item(bucket_item(admin_types::SR_BUCKET_META_LC_CONFIG, "logs")).await.unwrap();
    assert_eq!(world.meta.writes().last(), Some(&Write::Delete { bucket: "logs".into(), file: crate::BUCKET_LIFECYCLE_CONFIG.into() }), "no rules: the lifecycle is deleted");

    let mut newer = crate::internal::bucket::lifecycle::Lifecycle::default();
    newer.expiry_updated_at = Some(later());
    *world.meta.lifecycle.lock().unwrap() = Some((newer, later()));
    let writes = world.meta.writes().len();
    site.peer_bucket_lc_config_handler("logs", rules, at(10)).await.unwrap();
    assert_eq!(world.meta.writes().len(), writes, "the rules of the site are newer");

    world.meta.refuse("expiry");
    assert!(site.peer_bucket_lc_config_handler("logs", encode(b"<LifecycleConfiguration/>"), later() + chrono::Duration::hours(1)).await.is_err());
}

#[tokio::test]
async fn a_metadata_change_of_another_kind_is_merged_into_the_stored_metadata() {
    let (world, _peer) = world_with_peer().await;
    let site = &world.site;
    world.objects.add_bucket("photos", at(0));
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = at(0);
    world.store_bucket_file(&metadata);
    let mut item = bucket_item("bucket-metadata", "photos");
    item.updated_at = later();
    item.tags = encode(b"<Tagging><TagSet/></Tagging>");
    site.peer_replicate_bucket_item(item.clone()).await.unwrap();
    assert!(world.meta.writes().contains(&Write::Saved { bucket: "photos".into() }), "{:?}", world.meta.writes());
    let stored = world.meta.metadata.lock().unwrap().get("photos").cloned().unwrap();
    assert_eq!(stored.tagging_config_xml, b"<Tagging><TagSet/></Tagging>".to_vec());

    // the same content again changes nothing
    let saves = world.meta.writes().len();
    site.peer_bucket_metadata_update_handler(item.clone()).await.unwrap();
    assert_eq!(world.meta.writes().len(), saves);

    let mut without_time = item.clone();
    without_time.updated_at = Timestamp::default();
    assert!(site.peer_bucket_metadata_update_handler(without_time).await.is_err(), "a change without a time cannot be ordered");
    let mut garbled = item.clone();
    garbled.cors = Some("%%% not base64".into());
    assert!(site.peer_bucket_metadata_update_handler(garbled).await.is_err());
    world.meta.refuse("save");
    item.tags = encode(b"<Tagging><TagSet><Tag/></TagSet></Tagging>");
    assert!(site.peer_bucket_metadata_update_handler(item).await.is_err());
}

fn operation(bucket: &str, op: admin_types::BktOp) -> pb::BucketOpRequest {
    pb::BucketOpRequest { bucket: bucket.into(), operation: op.to_string(), ..Default::default() }
}

#[tokio::test]
async fn a_bucket_operation_a_peer_asks_for_is_done_here() {
    let (world, _peer) = world_with_peer().await;
    let site = &world.site;
    let layer = &world.layer;

    let mut make = operation("photos", admin_types::MAKE_WITH_VERSIONING_BKT_OP);
    make.lock_enabled = true;
    site.peer_bucket_op(layer, &make).await.unwrap();
    assert!(world.objects.buckets.lock().unwrap().contains_key("photos"));
    let metadata = world.meta.metadata.lock().unwrap().get("photos").cloned().unwrap();
    assert!(!metadata.versioning_config_xml.is_empty() && !metadata.object_lock_config_xml.is_empty(), "versioning and object lock are switched on");
    site.peer_bucket_op(layer, &make).await.unwrap();

    site.peer_bucket_op(layer, &operation("photos", admin_types::CONFIGURE_REPL_BKT_OP)).await.unwrap();
    assert_eq!(world.targets.set_calls().len(), 1, "a replication target towards the other site is set");

    assert!(site.peer_bucket_op(layer, &operation("photos", admin_types::DELETE_BUCKET_BKT_OP)).await.is_err(), "a delete that only names the bucket is refused");
    assert!(site.peer_bucket_op(layer, &operation("photos", admin_types::FORCE_DELETE_BUCKET_BKT_OP)).await.is_err(), "a force delete is refused");
    assert!(world.objects.buckets.lock().unwrap().contains_key("photos"), "the bucket is kept");
    let scope = site.bucket_delete_scope().await.unwrap();
    let time = |seconds| Some(pb::Time { seconds: at(seconds).unix(), nanos: 0 });
    let delete = pb::BucketOpRequest { scope, target_created_at: time(1), deleted_at: time(2), ..operation("photos", admin_types::SITE_DELETE_BUCKET_BKT_OP) };
    site.peer_bucket_op(layer, &delete).await.unwrap();
    assert!(!world.objects.buckets.lock().unwrap().contains_key("photos"), "the bucket the delete names is deleted");
    site.peer_bucket_op(layer, &operation("photos", admin_types::PURGE_DELETED_BUCKET_OP)).await.unwrap();
    assert!(site.peer_bucket_op(layer, &pb::BucketOpRequest { bucket: "photos".into(), operation: "Frobnicate".into(), ..Default::default() }).await.is_err());

    world.objects.fail("make_bucket");
    assert!(site.peer_bucket_op(layer, &make).await.is_err());
    world.objects.heal("make_bucket");
    world.meta.refuse("save");
    assert!(site.peer_bucket_op(layer, &make).await.is_err());
}

#[tokio::test]
async fn a_delete_of_a_peer_names_a_bucket_before_anything_is_kept_of_it() {
    let (world, _peer) = world_with_peer().await;
    let scope = world.site.bucket_delete_scope().await.unwrap();
    let time = |seconds| Some(pb::Time { seconds: at(seconds).unix(), nanos: 0 });
    // the system volume of the original server, whose name no Rust source holds
    let original = include_str!("../../../../tests/fixtures/vendor_compat.txt").lines().nth(1).expect("the fixture names the volume");
    for name in ["../escape", "a/b", original, ""] {
        let delete = pb::BucketOpRequest { scope: scope.clone(), target_created_at: time(1), deleted_at: time(2), ..operation(name, admin_types::SITE_DELETE_BUCKET_BKT_OP) };
        assert!(world.site.peer_bucket_op(&world.layer, &delete).await.is_err(), "{name:?} is no bucket name");
        let kept = crate::read_config(&crate::GLOBAL_CONTEXT, &world.layer, &crate::SrBucketDelete::path(name)).await;
        assert!(kept.is_err(), "nothing is kept of the delete of {name:?}");
    }
    let delete = pb::BucketOpRequest { scope, target_created_at: time(1), deleted_at: time(2), ..operation("not-yet-made", admin_types::SITE_DELETE_BUCKET_BKT_OP) };
    world.site.peer_bucket_op(&world.layer, &delete).await.unwrap();
    assert!(crate::read_config(&crate::GLOBAL_CONTEXT, &world.layer, &crate::SrBucketDelete::path("not-yet-made")).await.is_ok(), "a delete that arrives before the bucket is kept");
}

#[tokio::test]
async fn a_bucket_deleted_on_a_peer_is_deleted_here_only_while_the_setup_exists() {
    let world = World::new().await;
    world.objects.add_bucket("photos", at(0));
    let error = world.site.peer_bucket_delete_handler("photos", crate::DeleteBucketOptions::default()).await.unwrap_err();
    assert_eq!(error.to_string(), crate::ERR_SR_NOT_ENABLED.to_string());
    assert!(world.objects.buckets.lock().unwrap().contains_key("photos"));

    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(0));
    world.site.peer_bucket_delete_handler("photos", crate::DeleteBucketOptions::default()).await.unwrap();
    world.objects.add_bucket("photos", at(0));
    world.objects.fail("delete_bucket");
    assert!(world.site.peer_bucket_delete_handler("photos", crate::DeleteBucketOptions::default()).await.is_err());
}

#[tokio::test]
async fn a_create_older_than_the_local_deletion_does_not_bring_the_bucket_back() {
    let (world, _peer) = world_with_peer().await;
    world.objects.add_deleted_bucket("photos", Timestamp::default(), at(5));
    let make = pb::BucketOpRequest { created_at: Some(pb::Time { seconds: at(1).unix(), nanos: 0 }), ..operation("photos", admin_types::MAKE_WITH_VERSIONING_BKT_OP) };
    assert!(world.site.peer_bucket_op(&world.layer, &make).await.is_err(), "the replay is refused");
    assert!(world.objects.buckets.lock().unwrap().get("photos").is_some_and(|info| !info.deleted.is_zero()), "the bucket stays deleted");

    let newer = pb::BucketOpRequest { created_at: Some(pb::Time { seconds: at(9).unix(), nanos: 0 }), ..operation("photos", admin_types::MAKE_WITH_VERSIONING_BKT_OP) };
    world.site.peer_bucket_op(&world.layer, &newer).await.unwrap();
}

#[tokio::test]
async fn an_iam_item_a_peer_sends_is_routed_to_the_change_it_is() {
    let (world, _peer) = world_with_peer().await;
    let site = &world.site;
    let ctx = Ctx::background();
    let item = |kind: &str| admin_types::SRIAMItem { type_: kind.into(), updated_at: later(), ..Default::default() };

    let policy = admin_types::SRIAMItem { name: "readers".into(), policy: serde_json::to_vec(&reader_policy()).unwrap(), ..item(admin_types::SRIAM_ITEM_POLICY) };
    site.peer_replicate_iam_item(policy).await.unwrap();
    assert!(policy_exists(&world, "readers"));
    let blank = admin_types::SRIAMItem { name: "readers".into(), policy: b"null".to_vec(), ..item(admin_types::SRIAM_ITEM_POLICY) };
    site.peer_replicate_iam_item(blank).await.unwrap();
    assert!(!policy_exists(&world, "readers"), "a policy without content is a deletion");
    let broken = admin_types::SRIAMItem { name: "readers".into(), policy: b"{not a policy".to_vec(), ..item(admin_types::SRIAM_ITEM_POLICY) };
    assert!(site.peer_replicate_iam_item(broken).await.is_err());

    let user = admin_types::SRIAMUser { access_key: "bob".into(), is_delete_req: false, user_req: Some(admin_types::AddOrUpdateUserReq { secret_key: "bob-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() }) };
    site.peer_replicate_iam_item(admin_types::SRIAMItem { iam_user: Some(user), ..item(admin_types::SRIAM_ITEM_IAM_USER) }).await.unwrap();
    assert!(world.iam.get_user_info(&ctx, "bob").await.is_ok());
    let group = admin_types::SRGroupInfo { update_req: admin_types::GroupAddRemove { group: "devs".into(), members: vec!["bob".into()], status: admin_types::GROUP_ENABLED, is_remove: false } };
    site.peer_replicate_iam_item(admin_types::SRIAMItem { group_info: Some(group), ..item(admin_types::SRIAM_ITEM_GROUP_INFO) }).await.unwrap();
    assert_eq!(world.iam.get_group_description("devs").await.unwrap().members, vec!["bob".to_string()]);
    let account = admin_types::SRSvcAccChange { create: Some(admin_types::SRSvcAccCreate { parent: "bob".into(), access_key: "bob-svc".into(), secret_key: "bob-svc-secret-key".into(), status: "on".into(), ..Default::default() }), ..Default::default() };
    site.peer_replicate_iam_item(admin_types::SRIAMItem { svc_acc_change: Some(account), ..item(admin_types::SRIAM_ITEM_SVC_ACC) }).await.unwrap();
    assert!(world.iam.get_service_account(&ctx, "bob-svc").await.is_ok());
    let mapping = admin_types::SRPolicyMapping { user_or_group: "bob".into(), user_type: crate::REG_USER as i32, policy: String::new(), ..Default::default() };
    site.peer_replicate_iam_item(admin_types::SRIAMItem { policy_mapping: Some(mapping), ..item(admin_types::SRIAM_ITEM_POLICY_MAPPING) }).await.unwrap();
    assert!(site.peer_replicate_iam_item(item(admin_types::SRIAM_ITEM_STS_ACC)).await.is_err(), "an STS item without credentials is refused");
}

#[tokio::test]
async fn a_site_group_that_cannot_be_told_from_the_stored_state_deletes_no_bucket() {
    let (world, _peer) = world_with_peer().await;
    assert!(world.site.bucket_delete_scope().await.is_ok());
    let foreign = br#"{"ID":"other","StateHash":[1,2,3]}"#;
    crate::save_config(&crate::GLOBAL_CONTEXT, &world.layer, "config/silo/site-replication/scope.json", foreign).await.unwrap();
    let error = world.site.bucket_delete_scope().await.unwrap_err();
    assert!(error.to_string().contains("identity is unknown or changed"), "the original refuses every delete of a site that cannot name its group: {error}");
}
