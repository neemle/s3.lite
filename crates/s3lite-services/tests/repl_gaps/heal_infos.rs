//! What the replication makes of a version it is asked to heal: the resync decisions of a configuration, the facts the heal takes
//! from a version, the tasks the heal queues for deletes and purges of every status, and the entries of the heal that are dropped.
use crate::object_run::{DATA, rules_naming};
use crate::prelude::*;
use crate::replication::{Replication, SOURCE};
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_services::internal::crypto;
use s3lite_services::admin_types;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::collections::HashMap;
use tokio::sync::mpsc::channel;

type Task = Box<dyn ReplicationWorkerOperation>;

async fn config_of(replication: &Replication, bucket: &str) -> ReplicationConfig {
    let ctx = Ctx::background();
    let config = get_replication_config(&replication.server.app.buckets, &ctx, bucket).await.expect("the configuration");
    ReplicationConfig { config, remotes: replication.server.app.repl.targets().list_bucket_targets(&ctx, bucket).ok() }
}

fn version(replication: &Replication, name: &str) -> ObjectInfo {
    ObjectInfo {
        bucket: SOURCE.to_string(),
        name: name.to_string(),
        version_id: "00000000-0000-4000-8000-0000000000aa".to_string(),
        mod_time: s3lite_time::Timestamp::now(),
        e_tag: "etag".to_string(),
        size: 4,
        replication_status_internal: format!("{}=PENDING;", replication.arn),
        replication_status: bucket_replication::PENDING.clone(),
        ..Default::default()
    }
}

fn decision_of(arn: &str, replicate: bool) -> ReplicateDecision {
    ReplicateDecision { targets_map: HashMap::from([(arn.to_string(), ReplicateTargetDecision { replicate, synchronous: false, arn: arn.to_string(), id: "id".to_string() })]) }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_resync_of_a_configuration_decides_only_for_the_targets_it_holds_and_the_rule_selects() {
    let replication = Replication::start("heal-resync-decisions").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let marker = ObjectInfo { delete_marker: true, ..version(&replication, "marker") };

    // no configuration, no decision
    let none = ReplicationConfig::default();
    assert!(none.resync_with_state(app, &marker, &ReplicateDecision::default(), &HashMap::new()).await.empty());

    // a rule that is switched off selects no delete marker for a resync
    let metadata = app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    replication.server.make_bucket("orphan").await;
    metadata.update(&ctx, "orphan", "replication.xml", rules_naming("arn:s3lite:replication::other:dst").replace("<Status>Enabled</Status><Priority>", "<Status>Disabled</Status><Priority>").into_bytes()).await.expect("stored as it is");
    let narrow = ReplicationConfig { remotes: Some(admin_types::BucketTargets::default()), ..config_of(&replication, "orphan").await };
    assert!(narrow.resync_with_state(app, &marker, &ReplicateDecision::default(), &HashMap::new()).await.empty());

    // the decisions per target
    let remotes = admin_types::BucketTargets { targets: ["arn:a", "arn:b", "arn:c"].iter().map(|arn| admin_types::BucketTarget { arn: arn.to_string(), ..Default::default() }).collect(), ..Default::default() };
    let mut decision = decision_of("arn:a", true);
    decision.targets_map.insert("arn:b".to_string(), ReplicateTargetDecision { replicate: false, synchronous: false, arn: "arn:b".to_string(), id: "id".to_string() });
    let held = ReplicationConfig { remotes: Some(remotes.clone()), ..config_of(&replication, SOURCE).await };
    let decided = held.resync(&marker, &decision, &HashMap::new()).targets.expect("targets");
    assert_eq!(decided.keys().collect::<Vec<_>>(), vec!["arn:a"], "the target the decision does not name and the one it refuses are left out");
    let unheld = ReplicationConfig { remotes: None, ..held };
    assert!(unheld.resync(&marker, &decision, &HashMap::new()).targets.expect("targets").is_empty(), "a configuration without its targets decides nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_facts_the_heal_takes_from_a_version_follow_its_configuration_and_its_metadata() {
    let replication = Replication::start("heal-candidates").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let with_role = config_of(&replication, SOURCE).await;

    // the reset the version carries moves to the target of the role, and the sealed key marks the version as SSE-C
    let reset = format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_RESET}");
    let mut sealed = version(&replication, "sealed");
    sealed.user_defined.insert(reset, "reset-id;2024-01-02T03:04:05Z".to_string());
    sealed.user_defined.insert(crypto::META_SEALED_KEY_SSEC.to_string(), "c2VhbGVk".to_string());
    sealed.version_purge_status = bucket_replication::VERSION_PURGE_PENDING.clone();
    sealed.checksum = vec![1, 2, 3];
    let info = get_heal_replicate_object_info(app, sealed.clone(), &with_role).await;
    assert!(info.ssec && info.checksum == vec![1, 2, 3]);
    assert_eq!(info.version_purge_status_internal, format!("{}=PENDING;", with_role.config.as_ref().unwrap().role_arn));

    // without a configuration or with a configuration without a role nothing is adopted
    let plain = get_heal_replicate_object_info(app, version(&replication, "plain"), &ReplicationConfig::default()).await;
    assert!(!plain.ssec && plain.checksum.is_empty());
    let metadata = app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    replication.server.make_bucket("orphan").await;
    metadata.update(&ctx, "orphan", "replication.xml", rules_naming("arn:s3lite:replication::other:dst").into_bytes()).await.expect("stored as it is");
    let without_role = config_of(&replication, "orphan").await;
    let mut marker = version(&replication, "marker");
    marker.delete_marker = true;
    let info = get_heal_replicate_object_info(app, marker, &without_role).await;
    assert!(info.delete_marker);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_or_a_purge_of_any_status_is_queued_when_it_is_due_and_dropped_when_it_is_done() {
    let replication = Replication::start("heal-deletes").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let rcfg = config_of(&replication, SOURCE).await;
    let pool = replication.server.app.repl.pool_now().expect("the replication pool");
    let (worker, mut tasks) = channel::<Task>(100);
    *pool.workers.write() = vec![worker];
    let arn = replication.arn.clone();

    let mut cases = Vec::new();
    for status in ["PENDING", "FAILED", "COMPLETED", ""] {
        let mut marker = version(&replication, "marker");
        marker.delete_marker = true;
        marker.replication_status = bucket_replication::StatusType(status.to_string());
        marker.replication_status_internal = if status.is_empty() { String::new() } else { format!("{arn}={status};") };
        cases.push(marker);
    }
    for purge in ["PENDING", "FAILED", "COMPLETE"] {
        let mut purged = version(&replication, "purged");
        purged.replication_status = bucket_replication::StatusType(String::new());
        purged.replication_status_internal = String::new();
        purged.version_purge_status = bucket_replication::VersionPurgeStatusType(purge.to_string());
        purged.version_purge_status_internal = format!("{arn}={purge};");
        cases.push(purged);
    }
    for case in cases {
        let info = enqueue_replication_heal_in(app, &ctx, case, rcfg.clone(), 0).await;
        assert_eq!(info.bucket, SOURCE);
    }
    // a reset of the target asks for the marker once more, whatever it was done with before
    let in_a_day = s3lite_time::Timestamp(chrono::Utc::now() + chrono::Duration::days(1));
    let target = admin_types::BucketTarget { arn: arn.clone(), reset_id: "reset-1".to_string(), reset_before_date: in_a_day, ..Default::default() };
    let reset = ReplicationConfig { remotes: Some(admin_types::BucketTargets { targets: vec![target], ..Default::default() }), ..rcfg.clone() };
    for status in ["COMPLETED", "REPLICA", ""] {
        let mut marker = version(&replication, "marker");
        marker.delete_marker = true;
        marker.replication_status = bucket_replication::StatusType(status.to_string());
        marker.replication_status_internal = if status.is_empty() { String::new() } else { format!("{arn}={status};") };
        assert_eq!(enqueue_replication_heal_in(app, &ctx, marker, reset.clone(), 0).await.bucket, SOURCE);
    }
    let mut finished = version(&replication, "purged");
    finished.replication_status = bucket_replication::StatusType(String::new());
    finished.replication_status_internal = String::new();
    finished.version_purge_status = bucket_replication::VersionPurgeStatusType("COMPLETE".to_string());
    finished.version_purge_status_internal = format!("{arn}=COMPLETE;");
    assert_eq!(enqueue_replication_heal_in(app, &ctx, finished, rcfg.clone(), 0).await.bucket, SOURCE);
    let mut completed_purge = version(&replication, "purged");
    completed_purge.replication_status = bucket_replication::COMPLETED.clone();
    completed_purge.replication_status_internal = format!("{arn}=COMPLETED;");
    completed_purge.version_purge_status = bucket_replication::VERSION_PURGE_PENDING.clone();
    completed_purge.version_purge_status_internal = format!("{arn}=PENDING;");
    assert_eq!(enqueue_replication_heal_in(app, &ctx, completed_purge, rcfg.clone(), 0).await.bucket, SOURCE);
    let mut done_purge = version(&replication, "purged");
    done_purge.replication_status = bucket_replication::COMPLETED.clone();
    done_purge.replication_status_internal = format!("{arn}=COMPLETED;");
    done_purge.version_purge_status = bucket_replication::VersionPurgeStatusType("COMPLETE".to_string());
    done_purge.version_purge_status_internal = format!("{arn}=COMPLETE;");
    assert_eq!(enqueue_replication_heal_in(app, &ctx, done_purge, rcfg.clone(), 0).await.bucket, SOURCE);
    let mut queued = 0;
    while tasks.try_recv().is_ok() {
        queued += 1;
    }
    assert!(queued >= 3, "the pending and the failed deletes and the unfinished purges are queued ({queued})");

    // a version the heal drops before it asks anything
    let zero = ObjectInfo { mod_time: s3lite_time::Timestamp::default(), ..version(&replication, "zero") };
    let veeam = ObjectInfo { name: SYSTEM_XML_OBJECT.to_string(), ..version(&replication, "veeam") };
    for dropped in [zero, veeam] {
        assert!(enqueue_replication_heal_in(app, &ctx, dropped, rcfg.clone(), 0).await.bucket.is_empty());
    }
    let unheld = ReplicationConfig { remotes: None, ..rcfg.clone() };
    assert!(enqueue_replication_heal_in(app, &ctx, version(&replication, "no-remotes"), unheld, 0).await.bucket.is_empty());
    let done = ObjectInfo { replication_status: bucket_replication::COMPLETED.clone(), replication_status_internal: format!("{arn}=COMPLETED;"), ..version(&replication, "done") };
    assert!(!enqueue_replication_heal_in(app, &ctx, done, rcfg, 0).await.bucket.is_empty(), "the info of a version that is done is still returned");
    assert!(tasks.try_recv().is_err(), "nothing is queued for a version that is done");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_no_rule_applies_to_is_not_queued_for_the_heal() {
    let replication = Replication::start("heal-unversioned").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let rcfg = config_of(&replication, SOURCE).await;
    let metadata = app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    let suspended = "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>Suspended</Status></VersioningConfiguration>";
    metadata.update(&ctx, SOURCE, "versioning.xml", suspended.as_bytes().to_vec()).await.expect("versioning");
    let pool = replication.server.app.repl.pool_now().expect("the replication pool");
    let (worker, mut tasks) = channel::<Task>(10);
    *pool.workers.write() = vec![worker];
    let info = enqueue_replication_heal_in(app, &ctx, version(&replication, "unversioned"), rcfg, 0).await;
    assert!(!info.dsc.replicate_any());
    assert!(tasks.try_recv().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_a_version_that_waits_for_its_replication_is_scheduled_and_the_other_is_not() {
    let replication = Replication::start("heal-ilm-expiry").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let source = version(&replication, "expired");
    let pending = ObjectInfo { delete_marker: true, ..version(&replication, "expired") };
    schedule_ilm_expiry_replication_task(app, &ctx, replication.server.objects(), &source, &pending);
    let done = ObjectInfo { replication_status: bucket_replication::COMPLETED.clone(), ..pending.clone() };
    schedule_ilm_expiry_replication_task(app, &ctx, replication.server.objects(), &source, &done);
    assert!(ilm_expiry_replication_task(SOURCE, "expired", &pending).is_some() && ilm_expiry_replication_task(SOURCE, "expired", &done).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_synchronous_decision_is_queued_when_there_is_no_object_layer_to_replicate_with() {
    let replication = Replication::start("heal-sync-no-layer").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let stored = replication.server.put_object(SOURCE, "sync", DATA).await;
    let mut decision = decision_of(&replication.arn, true);
    decision.targets_map.get_mut(&replication.arn).expect("the target").synchronous = true;
    let pool = replication.server.app.repl.pool_now().expect("the replication pool");
    let (worker, mut tasks) = channel::<Task>(10);
    *pool.workers.write() = vec![worker];
    *app.infra.objects.write() = None;
    schedule_replication(app, &ctx, stored, decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    assert!(tasks.recv().await.is_some());
}
