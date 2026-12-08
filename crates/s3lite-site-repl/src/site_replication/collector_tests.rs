//! What a site reports about itself in a status request: its buckets with their configurations, the IAM data and the expiry rules.
use super::world_tests::*;
use crate::internal::bucket::lifecycle::Lifecycle;
use crate::{BucketMetadata, admin_types, time_is_zero};
use base64::Engine as _;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + seconds, 0)
}

fn encoded(document: &[u8]) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(document))
}

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

async fn joined() -> World {
    let world = World::new().await;
    world.join(&[]).await;
    world
}

async fn report(world: &World, options: admin_types::SRStatusOptions) -> crate::prelude::Result<admin_types::SRInfo> {
    world.site.site_replication_meta_info(repl_of(world), &world.layer, options).await
}

fn buckets_only() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { buckets: true, ..Default::default() }
}

fn about(entity: admin_types::SREntityType, value: &str) -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { entity, entity_value: value.into(), ..Default::default() }
}

fn stored(bucket: &str) -> BucketMetadata {
    let mut metadata = crate::new_bucket_metadata(bucket);
    metadata.created = at(0);
    metadata
}

fn expiry_lifecycle(rule: &str, days: u32, updated_at: Option<Timestamp>) -> Arc<Lifecycle> {
    let document = format!("<LifecycleConfiguration><Rule><ID>{rule}</ID><Status>Enabled</Status><Filter><Prefix>{rule}/</Prefix></Filter><Expiration><Days>{days}</Days></Expiration></Rule></LifecycleConfiguration>");
    let mut lifecycle = Lifecycle::unmarshal_xml_bytes(document.as_bytes()).unwrap();
    lifecycle.expiry_updated_at = updated_at;
    Arc::new(lifecycle)
}

#[tokio::test]
async fn the_report_of_a_bucket_carries_each_configuration_with_its_time_stamp() {
    let world = joined().await;
    world.objects.add_bucket("photos", at(0));
    let mut metadata = stored("photos");
    metadata.policy_config_json = br#"{"Version":"2012-10-17","Statement":[]}"#.to_vec();
    metadata.policy_config_updated_at = at(1);
    metadata.tagging_config_xml = b"<Tagging/>".to_vec();
    metadata.tagging_config_updated_at = at(2);
    metadata.versioning_config_xml = b"<VersioningConfiguration/>".to_vec();
    metadata.versioning_config_updated_at = at(3);
    metadata.object_lock_config_xml = b"<ObjectLockConfiguration/>".to_vec();
    metadata.object_lock_config_updated_at = at(4);
    metadata.quota_config_json = br#"{"quota":1024,"quotatype":"hard"}"#.to_vec();
    metadata.quota_config_updated_at = at(5);
    metadata.encryption_config_xml = b"<ServerSideEncryptionConfiguration/>".to_vec();
    metadata.encryption_config_updated_at = at(6);
    metadata.cors_config_xml = b"<CORSConfiguration/>".to_vec();
    metadata.cors_config_updated_at = at(7);
    metadata.replication_config_xml = b"<ReplicationConfiguration/>".to_vec();
    metadata.replication_config_updated_at = at(8);
    metadata.lifecycle_config = Some(expiry_lifecycle("expire-old", 30, Some(at(9))));
    world.meta.store(metadata.clone());

    let info = report(&world, buckets_only()).await.unwrap();
    assert_eq!(info.deployment_id, LOCAL_ID);
    let bucket = info.buckets.get("photos").expect("the bucket is reported");
    assert_eq!((bucket.created_at, time_is_zero(&bucket.deleted_at)), (at(0), true));
    assert_eq!((bucket.policy.clone(), bucket.policy_updated_at), (metadata.policy_config_json.clone(), at(1)));
    assert_eq!((bucket.tags.clone(), bucket.tag_config_updated_at), (encoded(b"<Tagging/>"), at(2)));
    assert_eq!((bucket.versioning.clone(), bucket.versioning_config_updated_at), (encoded(b"<VersioningConfiguration/>"), at(3)));
    assert_eq!((bucket.object_lock_config.clone(), bucket.object_lock_config_updated_at), (encoded(b"<ObjectLockConfiguration/>"), at(4)));
    assert_eq!((bucket.quota_config.clone(), bucket.quota_config_updated_at), (encoded(&metadata.quota_config_json), at(5)));
    assert_eq!((bucket.sse_config.clone(), bucket.sse_config_updated_at), (encoded(b"<ServerSideEncryptionConfiguration/>"), at(6)));
    assert_eq!((bucket.cors_config.clone(), bucket.cors_config_updated_at), (encoded(b"<CORSConfiguration/>"), at(7)));
    assert_eq!((bucket.replication_config.clone(), bucket.replication_config_updated_at), (encoded(b"<ReplicationConfiguration/>"), at(8)));
    let expiry = base64::engine::general_purpose::STANDARD.decode(bucket.expiry_lc_config.as_ref().expect("the expiry rules are reported")).unwrap();
    assert!(String::from_utf8(expiry).unwrap().contains("expire-old"));
    assert_eq!(bucket.expiry_lc_config_updated_at, at(9));
}

#[tokio::test]
async fn a_bucket_without_configurations_reports_none_and_a_lifecycle_without_expiry_time_reports_zero() {
    let world = joined().await;
    world.objects.add_bucket("plain", at(0));
    world.objects.add_bucket("aged", at(0));
    // no record on the drives at all: the bucket reports as a new one
    let mut aged = stored("aged");
    aged.lifecycle_config = Some(expiry_lifecycle("old", 7, None));
    world.meta.store(aged);

    let info = report(&world, buckets_only()).await.unwrap();
    let plain = info.buckets.get("plain").unwrap();
    assert!(plain.policy.is_empty() && plain.tags.is_none() && plain.versioning.is_none() && plain.object_lock_config.is_none());
    assert!(plain.quota_config.is_none() && plain.sse_config.is_none() && plain.cors_config.is_none() && plain.replication_config.is_none() && plain.expiry_lc_config.is_none());
    let aged = info.buckets.get("aged").unwrap();
    assert!(aged.expiry_lc_config.is_some());
    assert!(time_is_zero(&aged.expiry_lc_config_updated_at));
}

#[tokio::test]
async fn a_configuration_removed_from_a_bucket_counts_through_its_time_stamp_when_tombstones_are_kept() {
    let world = joined().await;
    for name in ["removed", "unborn", "stale"] {
        world.objects.add_bucket(name, at(0));
    }
    let mut removed = stored("removed");
    removed.tagging_config_updated_at = at(10);
    removed.quota_config_updated_at = at(11);
    removed.encryption_config_updated_at = at(12);
    world.meta.store(removed);
    // a bucket whose creation time is unknown, and one whose configurations were removed before it was created
    let mut unborn = stored("unborn");
    unborn.created = Timestamp::default();
    unborn.tagging_config_updated_at = at(10);
    world.meta.store(unborn);
    let mut stale = stored("stale");
    stale.tagging_config_updated_at = at(-10);
    stale.quota_config_updated_at = at(-10);
    stale.encryption_config_updated_at = at(-10);
    world.meta.store(stale);

    let tombstones = &repl_of(&world).site_replication_metadata_tombstones;
    let without = report(&world, buckets_only()).await.unwrap();
    for name in ["removed", "unborn", "stale"] {
        let bucket = without.buckets.get(name).unwrap();
        assert!(time_is_zero(&bucket.tag_config_updated_at) && time_is_zero(&bucket.quota_config_updated_at) && time_is_zero(&bucket.sse_config_updated_at), "{name}: tombstones are off");
    }

    tombstones.store(true, std::sync::atomic::Ordering::SeqCst);
    let with = report(&world, buckets_only()).await.unwrap();
    let removed = with.buckets.get("removed").unwrap();
    assert_eq!((removed.tag_config_updated_at, removed.quota_config_updated_at, removed.sse_config_updated_at), (at(10), at(11), at(12)));
    assert!(removed.tags.is_none() && removed.quota_config.is_none() && removed.sse_config.is_none());
    assert!(time_is_zero(&with.buckets.get("unborn").unwrap().tag_config_updated_at), "a bucket without a creation time has no tombstones");
    let stale = with.buckets.get("stale").unwrap();
    assert!(time_is_zero(&stale.tag_config_updated_at) && time_is_zero(&stale.quota_config_updated_at) && time_is_zero(&stale.sse_config_updated_at), "a removal older than the bucket is no tombstone");
}

#[tokio::test]
async fn a_deleted_bucket_is_reported_only_when_asked_for_and_without_configurations() {
    let world = joined().await;
    world.objects.add_bucket("live", at(0));
    world.objects.add_deleted_bucket("gone", at(0), at(5));
    world.objects.add_deleted_bucket("again", at(9), at(5));
    let mut gone = stored("gone");
    gone.policy_config_json = br#"{"Version":"2012-10-17","Statement":[]}"#.to_vec();
    world.meta.store(gone);

    let hidden = report(&world, buckets_only()).await.unwrap();
    assert_eq!(hidden.buckets.keys().cloned().collect::<Vec<_>>(), vec!["live".to_string()]);

    let shown = report(&world, admin_types::SRStatusOptions { show_deleted: true, ..buckets_only() }).await.unwrap();
    let mut names: Vec<String> = shown.buckets.keys().cloned().collect();
    names.sort();
    assert_eq!(names, vec!["again".to_string(), "gone".to_string(), "live".to_string()]);
    let gone = shown.buckets.get("gone").unwrap();
    assert_eq!((gone.created_at, gone.deleted_at), (at(0), at(5)));
    assert!(gone.policy.is_empty(), "the configurations of a deleted bucket are not reported");
    assert_eq!(shown.buckets.get("again").unwrap().deleted_at, at(5), "a bucket created again after its deletion is live, and still carries the time");
}

#[tokio::test]
async fn the_report_of_one_bucket_is_that_bucket_or_nothing_at_all() {
    let world = joined().await;
    world.objects.add_bucket("photos", at(0));
    world.objects.add_bucket("other", at(0));
    world.seed_iam().await;

    let one = report(&world, about(admin_types::SR_BUCKET_ENTITY, "photos")).await.unwrap();
    assert_eq!(one.buckets.keys().cloned().collect::<Vec<_>>(), vec!["photos".to_string()]);

    let asked_for_everything = admin_types::SRStatusOptions { policies: true, ..about(admin_types::SR_BUCKET_ENTITY, "nothing-here") };
    let none = report(&world, asked_for_everything).await.unwrap();
    assert_eq!(none.buckets.keys().count(), 0);
    assert_eq!(none.policies.keys().count(), 0, "a bucket that does not exist ends the report: no IAM data follows");

    world.objects.fail("get_bucket_info");
    assert!(report(&world, about(admin_types::SR_BUCKET_ENTITY, "photos")).await.is_err());
    world.objects.heal("get_bucket_info");
    world.objects.fail("list_buckets");
    assert!(report(&world, buckets_only()).await.is_err());
    world.objects.heal("list_buckets");
    world.meta.unreadable();
    assert!(report(&world, buckets_only()).await.is_err(), "a record that cannot be read fails the report instead of reporting a new bucket");
}

fn names<Entity>(map: &admin_types::nullable_map::WireMap<String, Entity>) -> Vec<String> {
    let mut names: Vec<String> = map.keys().cloned().collect();
    names.sort();
    names
}

fn everything_iam() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { users: true, groups: true, policies: true, ..Default::default() }
}

#[tokio::test]
async fn the_report_lists_the_policies_users_and_groups_of_the_site() {
    let world = joined().await;
    world.seed_iam().await;
    let root_account = crate::NewServiceAccountOpts { access_key: "root-svc".into(), secret_key: "root-svc-secret-key".into(), ..Default::default() };
    world.iam.new_service_account(&s3lite_ctx::Ctx::background(), ROOT_KEY, Vec::new(), root_account).await.unwrap();

    let info = report(&world, everything_iam()).await.unwrap();
    let readers = info.policies.get("readers").expect("the policy is reported");
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&readers.policy).unwrap(), serde_json::to_value(reader_policy()).unwrap());
    assert!(!time_is_zero(&readers.updated_at));
    assert_eq!(names(&info.user_policies), vec!["alice".to_string()]);
    let mapping = info.user_policies.get("alice").unwrap();
    assert_eq!((mapping.is_group, mapping.user_or_group.as_str(), mapping.policy.as_str()), (false, "alice", "readers"));
    assert_eq!(names(&info.user_info_map), vec!["alice".to_string(), "alice-svc".to_string()], "the accounts of the root user and the site replicator are replicated by other means");
    assert_eq!(info.user_info_map.get("alice").unwrap().status, "on");
    assert_eq!(names(&info.group_policies), vec!["devs".to_string()]);
    let mapping = info.group_policies.get("devs").unwrap();
    assert_eq!((mapping.is_group, mapping.user_or_group.as_str(), mapping.policy.as_str()), (true, "devs", "readers"));
    let group = info.group_desc_map.get("devs").unwrap();
    assert_eq!(group.members, vec!["alice".to_string()]);
}

#[tokio::test]
async fn the_report_of_one_entity_holds_that_entity_only() {
    let world = joined().await;
    world.seed_iam().await;

    let user = report(&world, about(admin_types::SR_USER_ENTITY, "alice")).await.unwrap();
    assert_eq!((names(&user.user_policies), names(&user.user_info_map)), (vec!["alice".to_string()], vec!["alice".to_string()]));
    assert_eq!(names(&user.group_policies).len() + names(&user.group_desc_map).len() + names(&user.policies).len(), 0);
    let nobody = report(&world, about(admin_types::SR_USER_ENTITY, "nobody")).await.unwrap();
    assert_eq!(names(&nobody.user_policies).len() + names(&nobody.user_info_map).len(), 0);

    let group = report(&world, about(admin_types::SR_GROUP_ENTITY, "devs")).await.unwrap();
    assert_eq!((names(&group.group_policies), names(&group.group_desc_map)), (vec!["devs".to_string()], vec!["devs".to_string()]));
    let nobody = report(&world, about(admin_types::SR_GROUP_ENTITY, "nobody")).await.unwrap();
    assert_eq!(names(&nobody.group_policies).len() + names(&nobody.group_desc_map).len(), 0);

    let policy = report(&world, about(admin_types::SR_POLICY_ENTITY, "readers")).await.unwrap();
    assert_eq!(names(&policy.policies), vec!["readers".to_string()]);
    let nothing = report(&world, about(admin_types::SR_POLICY_ENTITY, "nothing")).await.unwrap();
    assert_eq!(names(&nothing.policies).len(), 0);
}

#[tokio::test]
async fn the_expiry_rules_of_the_live_buckets_are_reported_by_their_id() {
    let world = joined().await;
    world.objects.add_bucket("logs", at(0));
    world.objects.add_bucket("tmp", at(0));
    world.objects.add_deleted_bucket("old", at(0), at(5));
    for (bucket, rule, days) in [("logs", "expire-logs", 30), ("tmp", "expire-tmp", 1), ("old", "expire-old", 9)] {
        let mut metadata = stored(bucket);
        metadata.lifecycle_config = Some(expiry_lifecycle(rule, days, Some(at(20))));
        world.meta.store(metadata);
    }
    world.objects.add_bucket("plain", at(0));
    world.meta.store(stored("plain"));

    let options = admin_types::SRStatusOptions { ilm_expiry_rules: true, ..Default::default() };
    let all = report(&world, options.clone()).await.unwrap();
    assert_eq!(names(&all.ilm_expiry_rules), vec!["expire-logs".to_string(), "expire-tmp".to_string()], "the deleted bucket has no rules to replicate");
    let rule = all.ilm_expiry_rules.get("expire-logs").unwrap();
    assert_eq!((rule.bucket.as_str(), rule.updated_at), ("logs", at(20)));
    assert!(rule.ilm_rule.contains("<Days>30</Days>"));

    let one = report(&world, about(admin_types::SRILM_EXPIRY_RULE_ENTITY, "expire-tmp")).await.unwrap();
    assert_eq!(names(&one.ilm_expiry_rules), vec!["expire-tmp".to_string()]);
    let none = report(&world, about(admin_types::SRILM_EXPIRY_RULE_ENTITY, "expire-nothing")).await.unwrap();
    assert_eq!(names(&none.ilm_expiry_rules).len(), 0);

    world.objects.fail("list_buckets");
    assert!(report(&world, options.clone()).await.is_err());
    world.objects.heal("list_buckets");
    world.meta.unreadable();
    assert!(report(&world, options).await.is_err());
}

#[tokio::test]
async fn the_iam_report_is_served_from_the_cache_until_the_cache_is_old() {
    let world = joined().await;
    world.seed_iam().await;
    let options = || admin_types::SRStatusOptions { peer_state: true, ..everything_iam() };
    assert!(!world.site.get_sr_cached_iam_info().1);
    let first = report(&world, options()).await.unwrap();
    assert!(first.user_info_map.get("alice").is_some());
    assert!(world.site.get_sr_cached_iam_info().1);

    let bob = admin_types::AddOrUpdateUserReq { secret_key: "bob-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() };
    world.iam.create_user(&s3lite_ctx::Ctx::background(), "bob", bob).await.unwrap();
    let cached = report(&world, options()).await.unwrap();
    assert!(cached.user_info_map.get("bob").is_none(), "the cached report is served");
    assert_eq!(cached.state.name, "London", "the peer state belongs to the request, not to the cache");

    world.site.iam_meta_cache.write().last_update = Timestamp::now() - chrono::Duration::hours(2);
    assert!(!world.site.get_sr_cached_iam_info().1, "the cache is too old");
    let fresh = report(&world, options()).await.unwrap();
    assert!(fresh.user_info_map.get("bob").is_some());

    let with_buckets = admin_types::SRStatusOptions { buckets: true, ..options() };
    world.iam.create_user(&s3lite_ctx::Ctx::background(), "carol", admin_types::AddOrUpdateUserReq { secret_key: "carol-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() }).await.unwrap();
    assert!(report(&world, with_buckets).await.unwrap().user_info_map.get("carol").is_some(), "a report with buckets never uses the cache");
}

/// How many reads of the drives the report survives: the report fails with the faulty drive for every smaller number.
async fn reads_survived(world: &World, options: &admin_types::SRStatusOptions) -> usize {
    for reads in 0..64 {
        world.objects.fail_after("walk", reads);
        let result = report(world, options.clone()).await;
        world.objects.heal("walk");
        match result {
            Ok(_) => return reads,
            Err(error) => assert!(error.to_string().to_lowercase().contains("faulty"), "after {reads} reads: {error}"),
        }
    }
    panic!("the report never succeeded");
}

#[tokio::test]
async fn a_drive_that_fails_at_any_read_fails_the_report_with_that_error() {
    let world = joined().await;
    world.seed_iam().await;
    let users = reads_survived(&world, &admin_types::SRStatusOptions { users: true, ..Default::default() }).await;
    let groups = reads_survived(&world, &admin_types::SRStatusOptions { groups: true, ..Default::default() }).await;
    assert!(users >= 1 && groups >= 1, "the users and the groups are read from the drives: {users} {groups}");
}
