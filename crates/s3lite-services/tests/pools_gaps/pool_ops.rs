//! Operations of a node with several pools that act on the copies of an object in all of them: tags, health, the
//! transition into a tier, the check of abandoned parts, the copy of an object and the delete of an object whose
//! lookup fails.
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, V3, compliance_lock, payload, precondition};
use crate::warm::register_tier;
use s3lite_services::admin_types::HealOpts;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{CopySpec, ObjectOptions, ObjectRef, TransitionOptions};
use s3lite_services::cmd::PoolDecommissionInfo;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::reader_of;
use s3lite_types::cmd::{
    InsufficientWriteQuorum, ObjectInfo, ObjectLocked, ObjectNameInvalid, ObjectNotFound, PreConditionFailed, VersionNotFound,
    is_data_movement_over_write_err,
};
use s3lite_types::reloc::erasure::HealthOptions;
use s3lite_types::reloc::readers::new_put_obj_reader;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete, ObjectV};
use std::collections::HashMap;
use std::sync::Arc;

fn stamp_key() -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}")
}

fn tags_in(info: &ObjectInfo) -> String {
    info.user_tags.clone()
}

/// A version in two pools: the older copy in the first one.
async fn two_copies(cluster: &Cluster, object: &str) {
    cluster.put_version(0, object, V1, 300).await;
    cluster.put_version(1, object, V1, 100).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_put_on_an_object_reach_every_copy_and_are_read_back_and_deleted() {
    let cluster = Cluster::start("pg-tags", 2).await;
    two_copies(&cluster, "o").await;
    let ctx = Ctx::background();

    let tagged = cluster.objects().put_object_tags(&ctx, ObjectRef::new(BUCKET, "o"), "color=blue", ObjectOptions::default()).await.expect("tags");

    assert_eq!(tags_in(&tagged), "color=blue");
    for pool in 0..2 {
        assert_eq!(tags_in(&cluster.get_in(pool, "o", V1).await.expect("copy")), "color=blue", "pool {pool}");
    }
    let read = cluster.objects().get_object_tags(&ctx, BUCKET, "o", ObjectOptions::default()).await.expect("tags").expect("some tags");
    assert_eq!(read.string(), "color=blue");

    cluster.objects().delete_object_tags(&ctx, BUCKET, "o", ObjectOptions::default()).await.expect("deleted");
    for pool in 0..2 {
        assert_eq!(tags_in(&cluster.get_in(pool, "o", V1).await.expect("copy")), "", "pool {pool}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_put_without_the_lock_are_stored_and_the_revision_of_the_tags_moves_past_every_copy() {
    let cluster = Cluster::start("pg-tags-revision", 2).await;
    let (old, new) = ("2024-01-01T00:00:00.000000001Z", "2024-01-01T00:00:00.000000003Z");
    for (pool, age, stamp) in [(0, 300, old), (1, 100, new)] {
        let user_defined: HashMap<String, String> = [("X-Amz-Tagging".to_string(), "a=1".to_string()), (stamp_key(), stamp.to_string())].into_iter().collect();
        cluster.put_in(pool, "o", b"data", ObjectOptions { user_defined, ..Cluster::version_options(V1, age) }).await;
    }
    let asked = ObjectOptions { no_lock: true, user_defined: [(stamp_key(), "2024-01-01T00:00:00.000000002Z".to_string())].into_iter().collect(), ..Default::default() };

    cluster.objects().put_object_tags(&Ctx::background(), ObjectRef::new(BUCKET, "o"), "b=2", asked).await.expect("tags");

    let stamps: Vec<String> = futures::future::join_all((0..2).map(|pool| cluster.get_in(pool, "o", V1))).await.into_iter().map(|info| info.expect("copy").user_defined.get(&stamp_key()).cloned().unwrap_or_default()).collect();
    assert_eq!(stamps[0], stamps[1], "every copy holds one revision");
    assert!(stamps[0].as_str() > new, "the revision is past the newest one that a copy holds: {stamps:?}");
    for pool in 0..2 {
        assert_eq!(tags_in(&cluster.get_in(pool, "o", V1).await.expect("copy")), "b=2", "pool {pool}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tags_of_an_object_that_does_not_exist_are_a_not_found() {
    let cluster = Cluster::start("pg-tags-missing", 2).await;
    let ctx = Ctx::background();

    let put = cluster.objects().put_object_tags(&ctx, ObjectRef::new(BUCKET, "nothing"), "a=1", ObjectOptions::default()).await.expect_err("no object");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&put).is_some(), "{put:#}");
    let read = cluster.objects().get_object_tags(&ctx, BUCKET, "nothing", ObjectOptions::default()).await.expect_err("no object");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&read).is_some(), "{read:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_of_a_node_tells_every_set_of_every_pool() {
    let cluster = Cluster::start("pg-health", 2).await;
    let ctx = Ctx::background();

    let report = cluster.objects().health(&ctx, HealthOptions::default()).await;

    assert!(report.healthy && report.healthy_read && report.healing_drives == 0, "{report:?}");
    assert_eq!((report.read_quorum, report.write_quorum), (2, 3));
    assert_eq!(report.es_health.len(), 2);
    for set in &report.es_health {
        assert!(set.healthy && set.healthy_read && set.healthy_drives == DRIVES as i32 && set.healing_drives == 0, "{set:?}");
    }
    // a node whose drives are all on this node loses every set when it is taken down for maintenance
    let maintenance = cluster.objects().health(&ctx, HealthOptions { maintenance: true, ..Default::default() }).await;
    assert!(!maintenance.healthy && !maintenance.healthy_read, "{maintenance:?}");
    assert!(maintenance.es_health.iter().all(|set| set.maintenance && set.healthy_drives == 0), "{:?}", maintenance.es_health);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_is_healing_is_counted_in_its_set_and_does_not_make_a_node_in_service_unhealthy() {
    let cluster = Cluster::start("pg-health-healing", 2).await;
    let tracker = std::path::Path::new(&cluster.drive_paths()[0]).join(".s3lite.sys").join("buckets").join(".healing.bin");
    std::fs::create_dir_all(tracker.parent().expect("directory")).expect("directory");
    std::fs::write(&tracker, [0xc1]).expect("a healing tracker");
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await; // the info of a drive is cached for a second
    let ctx = Ctx::background();

    let serving = cluster.objects().health(&ctx, HealthOptions::default()).await;
    assert!(serving.healthy && serving.healing_drives == 0, "{serving:?}");
    assert_eq!(serving.es_health[0].healing_drives, 1, "the set knows the drive is healing");

}

#[tokio::test(flavor = "multi_thread")]
async fn a_set_without_a_quorum_of_online_drives_is_reported_unhealthy_with_or_without_logging() {
    let cluster = Cluster::start("pg-health-quorum", 2).await;
    for drive in 0..3 {
        cluster.faults.inject(Rule::failing(Op::DiskInfo, drive));
    }
    let ctx = Ctx::background();

    for no_logging in [false, true] {
        let report = cluster.objects().health(&ctx, HealthOptions { no_logging, ..Default::default() }).await;
        assert!(!report.healthy && !report.healthy_read, "{report:?}");
        assert!(!report.es_health[0].healthy && report.es_health[1].healthy, "only the first pool lost its drives");
        assert_eq!(report.es_health[0].healthy_drives, 1);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_two_pools_hold_goes_to_the_tier_from_the_pool_that_holds_the_newest_copy() {
    let cluster = Cluster::start("pg-transition", 2).await;
    register_tier(&cluster);
    let written = cluster.put_version(1, "o", V1, 100).await;
    let ctx = Ctx::background();
    let options = |no_lock| ObjectOptions {
        version_id: V1.to_string(),
        versioned: true,
        m_time: written.mod_time,
        no_lock,
        transition: TransitionOptions { tier: crate::warm::TIER.to_string(), e_tag: written.e_tag.clone(), ..Default::default() },
        ..Default::default()
    };

    cluster.objects().transition_object(&ctx, BUCKET, "o", options(false)).await.expect("transition");

    assert_eq!(cluster.get_in(1, "o", V1).await.expect("copy").transitioned_object.status, "complete");
    let missing = cluster.objects().transition_object(&ctx, BUCKET, "nothing", options(true)).await.expect_err("no object");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&missing).is_some(), "{missing:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_for_abandoned_parts_runs_in_every_pool_that_is_not_being_decommissioned() {
    let cluster = Cluster::start("pg-abandoned", 2).await;
    two_copies(&cluster, "o").await;
    let ctx = Ctx::background();

    for options in [HealOpts { remove: true, ..Default::default() }, HealOpts { remove: true, no_lock: true, ..Default::default() }, HealOpts { dry_run: true, ..Default::default() }] {
        cluster.objects().check_abandoned_parts(&ctx, BUCKET, "o", options).await.expect("nothing is abandoned");
    }
    cluster.pools().pool_meta.write().pools[0].decommission = Some(PoolDecommissionInfo::default());
    cluster.objects().check_abandoned_parts(&ctx, BUCKET, "o", HealOpts { remove: true, ..Default::default() }).await.expect("the pool that is decommissioned is not asked");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tiered_object_cannot_be_moved_by_a_node_with_one_pool_and_not_onto_its_own_pool() {
    let single = Cluster::start("pg-decom-tiered-single", 1).await;
    let refused = single.objects().decom_tiered_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), Default::default(), ObjectOptions::default()).await.expect_err("one pool");
    assert!(refused.to_string().contains("error decommissioning"), "{refused:#}");

    let cluster = Cluster::start("pg-decom-tiered-same", 2).await;
    crate::rebalance::arm_pool(&cluster, 1).await;
    let written = cluster.put_null(0, "o", 100).await;
    let options = ObjectOptions { data_movement: true, src_pool_idx: 0, m_time: written.mod_time, ..Default::default() };
    let same = cluster.objects().decom_tiered_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), Default::default(), options.clone()).await.expect_err("the only pool that takes writes is the source");
    assert!(is_data_movement_over_write_err(&same), "{same:#}");
    let locked = cluster.objects().decom_tiered_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), Default::default(), ObjectOptions { no_lock: true, ..options }).await.expect_err("the same without the lock");
    assert!(is_data_movement_over_write_err(&locked), "{locked:#}");
}

// -- delete

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_that_names_a_locked_version_is_refused_and_one_that_names_an_unlocked_version_replaces_it() {
    let cluster = Cluster::start("pg-marker-over-lock", 2).await;
    cluster.put_in(0, "o", b"data", ObjectOptions { user_defined: compliance_lock(), ..Cluster::version_options(V1, 200) }).await;
    cluster.put_version(1, "o", V2, 100).await;
    let marker_for = |version: &str| ObjectOptions { versioned: true, delete_marker: true, version_id: version.to_string(), refuse_locked_overwrite: true, ..Default::default() };

    let refused = cluster.delete("o", marker_for(V1)).await.expect_err("the version is locked");
    assert!(s3lite_errkit::find::<_, ObjectLocked>(&refused).is_some(), "{refused:#}");
    assert!(cluster.holds(0, "o", V1).await, "nothing changed");

    cluster.delete("o", marker_for(V2)).await.expect("a version that is not locked may be replaced");
    let absent = cluster.delete("o", marker_for(V3)).await.expect_err("a version that does not exist cannot be replaced");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&absent).is_some(), "{absent:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_over_a_version_whose_pool_cannot_be_read_fails_with_that_failure() {
    let cluster = Cluster::start("pg-marker-unreadable", 2).await;
    cluster.put_version(0, "o", V1, 100).await;
    for drive in 0..3 {
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive));
        cluster.faults.inject(Rule::failing(Op::ReadXl, drive));
    }

    let failed = cluster.delete("o", ObjectOptions { versioned: true, delete_marker: true, version_id: V1.to_string(), refuse_locked_overwrite: true, ..Default::default() }).await.expect_err("unreadable");

    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&failed).is_none(), "{failed:#}");
    cluster.faults.clear();
    assert!(cluster.holds(0, "o", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_that_moves_data_is_refused_a_destination_that_is_its_own_source() {
    let cluster = Cluster::start("pg-marker-same-pool", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    let marker = cluster.marker_in(0, "o", 100).await;
    let options = ObjectOptions { data_movement: true, src_pool_idx: 0, m_time: marker.mod_time, versioned: true, delete_marker: true, version_id: marker.version_id.clone(), ..Default::default() };

    let refused = cluster.delete("o", options).await.expect_err("the pool of the object is the source");

    assert!(is_data_movement_over_write_err(&refused), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_that_no_pool_can_read_cannot_be_deleted_for_lack_of_a_write_quorum() {
    let cluster = Cluster::start_unversioned("pg-delete-unreadable", 2).await;
    cluster.put_null(0, "o", 10).await;
    for drive in 0..3 {
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive));
        cluster.faults.inject(Rule::failing(Op::ReadXl, drive));
    }

    let refused = cluster.delete("o", ObjectOptions::default()).await.expect_err("no quorum");

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&refused).is_some(), "{refused:#}");
    cluster.faults.clear();
    assert!(cluster.has_entry(0, "o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conditional_delete_of_a_version_judges_that_version_and_a_node_with_one_pool_reports_what_is_missing() {
    let cluster = Cluster::start("pg-conditional-single", 1).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(0, "o", V2, 200).await;
    let marker = cluster.marker_in(0, "o", 100).await;
    let conditional = |version: &str, check| ObjectOptions { versioned: true, version_id: version.to_string(), check_precond_fn: Some(check), ..Default::default() };

    // the condition sees the version that is addressed, not the latest one
    let (passes, seen) = precondition(false);
    cluster.delete("o", conditional(V1, passes)).await.expect("the delete");
    assert_eq!(seen.lock()[0].version_id, V1);
    assert!(!cluster.holds(0, "o", V1).await && cluster.holds(0, "o", V2).await);

    // the condition sees a delete marker as a marker
    let (fails, seen) = precondition(true);
    let refused = cluster.delete("o", conditional(&marker.version_id, fails)).await.expect_err("the condition fails");
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&refused).is_some(), "{refused:#}");
    assert!(seen.lock()[0].delete_marker);

    // a version that is not there is a version that is not found
    let (never, seen) = precondition(false);
    let absent = cluster.delete("o", conditional(V3, never)).await.expect_err("no such version");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&absent).is_some(), "{absent:#}");
    assert!(seen.lock().is_empty(), "nothing is judged");
    let (never, _) = precondition(false);
    let nothing = cluster.delete("nothing", conditional(V3, never)).await.expect_err("no such object");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&nothing).is_some(), "an absent key is an absent version: {nothing:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_purge_of_a_version_of_a_missing_object_needs_every_drive_to_prove_its_absence() {
    let cluster = Cluster::start("pg-purge-absent", 1).await;
    let purge = ObjectOptions { versioned: true, version_id: V1.to_string(), ..Default::default() };
    let absent = cluster.delete("ghost", purge.clone()).await.expect_err("no object");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&absent).is_some() || s3lite_errkit::find::<_, VersionNotFound>(&absent).is_some(), "{absent:#}");

    for drive in 0..DRIVES {
        cluster.faults.inject(Rule::failing(Op::ReadXl, drive));
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive));
    }
    let unproven = cluster.delete("ghost", purge).await.expect_err("unproven");
    cluster.faults.clear();
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&unproven).is_none() && s3lite_errkit::find::<_, VersionNotFound>(&unproven).is_none(), "an absence that cannot be proven is not a not found: {unproven:#}");
}

// -- batch delete

fn named(object: &str, version_id: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: object.to_string(), version_id: version_id.to_string() }, ..Default::default() }
}

async fn batch(cluster: &Cluster, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<anyhow::Error>>) {
    cluster.objects().delete_objects(&Ctx::background(), BUCKET, objects, options).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_of_versioned_deletes_adds_a_marker_to_each_object_and_removes_no_data() {
    let cluster = Cluster::start("pg-batch-markers", 2).await;
    cluster.put_version(0, "a", V1, 200).await;
    cluster.put_version(1, "b", V1, 200).await;

    let (deleted, errs) = batch(&cluster, vec![named("a", ""), named("b", "")], ObjectOptions { versioned: true, ..Default::default() }).await;

    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    assert!(deleted.iter().all(|object| !object.delete_marker_version_id.is_empty()), "a marker for each: {deleted:?}");
    assert!(cluster.holds(0, "a", V1).await && cluster.holds(1, "b", V1).await, "the data stays");
    assert!(cluster.info("a", "").await.is_err() && cluster.info("b", "").await.is_err(), "the markers hide the objects");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_versioning_of_a_prefix_decides_for_each_object_of_a_batch_whether_it_gets_a_marker() {
    let cluster = Cluster::start("pg-batch-prefix", 2).await;
    cluster.put_version(0, "kept/a", V1, 200).await;
    cluster.put_null(1, "plain/b", 200).await;
    let options = ObjectOptions { prefix_enabled_fn: Some(Arc::new(|name: &str| name.starts_with("kept/"))), ..Default::default() };

    let (_, errs) = batch(&cluster, vec![named("kept/a", ""), named("plain/b", "")], options).await;

    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    assert!(cluster.holds(0, "kept/a", V1).await, "a versioned prefix keeps the data under a marker");
    assert!(!cluster.has_entry(1, "plain/b"), "an unversioned prefix loses the object");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_that_asks_for_every_version_of_an_object_is_not_supported() {
    let cluster = Cluster::start("pg-batch-all-versions", 2).await;
    cluster.put_version(0, "a", V1, 200).await;

    let (_, errs) = batch(&cluster, vec![named("a", ""), named("b", "")], ObjectOptions { delete_all_versions: true, ..Default::default() }).await;

    assert!(errs.iter().all(Option::is_some), "{errs:?}");
    assert!(cluster.holds(0, "a", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_names_of_a_batch_that_are_not_valid_fail_alone_and_the_others_are_deleted() {
    let cluster = Cluster::start_unversioned("pg-batch-names", 2).await;
    cluster.put_null(0, "good", 10).await;
    let too_long = "x".repeat(1100);

    let (deleted, errs) = batch(&cluster, vec![named("good", ""), named("", ""), named(&too_long, "")], ObjectOptions::default()).await;

    assert!(errs[0].is_none(), "{errs:?}");
    for failure in &errs[1..] {
        assert!(s3lite_errkit::find::<_, ObjectNameInvalid>(failure.as_ref().expect("an error")).is_some(), "{failure:?}");
    }
    assert!(deleted[0].found && !cluster.has_entry(0, "good"));

    let (_, errs) = batch(&cluster, vec![named("", "")], ObjectOptions::default()).await;
    assert!(errs[0].is_some(), "a batch of names that are all invalid deletes nothing");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_whose_lock_cannot_be_taken_fails_every_object_and_deletes_nothing() {
    let cluster = Cluster::start_unversioned("pg-batch-lock", 2).await;
    cluster.put_null(0, "a", 10).await;
    cluster.put_null(1, "b", 10).await;
    let token = tokio_util::sync::CancellationToken::new();
    let canceled = Ctx::from(token.clone());
    token.cancel();

    let (_, errs) = cluster.objects().delete_objects(&canceled, BUCKET, vec![named("a", ""), named("b", "")], ObjectOptions::default()).await;

    assert!(errs.iter().all(Option::is_some), "{errs:?}");
    assert!(cluster.has_entry(0, "a") && cluster.has_entry(1, "b"));
}

// -- copy

/// The spec of a copy: the source as it is stored, with a reader of its bytes.
async fn spec_of<'a>(cluster: &Cluster, source: &'a str, destination: &'a str, options: (ObjectOptions, ObjectOptions), metadata_only: bool) -> CopySpec<'a> {
    let (src_opts, dst_opts) = options;
    let info = cluster.info(source, &src_opts.version_id).await.expect("the source");
    let data = payload(info.size as usize);
    let mut src_info = ObjectInfo { metadata_only, ..info };
    src_info.put_obj_reader = Some(Arc::new(new_put_obj_reader(match reader_of(&data).reader {
        Some(reader) => reader,
        None => unreachable!("a reader of bytes"),
    })));
    CopySpec { src_bucket: BUCKET, src_object: source, dst_bucket: BUCKET, dst_object: destination, src_info, src_opts, dst_opts }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_to_another_key_writes_the_data_where_the_object_layer_places_it() {
    let cluster = Cluster::start_unversioned("pg-copy-data", 2).await;
    crate::rebalance::arm_pool(&cluster, 0).await;
    cluster.put_in(0, "source", &payload(3000), ObjectOptions::default()).await;
    let spec = spec_of(&cluster, "source", "target", (ObjectOptions::default(), ObjectOptions::default()), false).await;

    let copied = cluster.objects().copy_object(&Ctx::background(), spec).await.expect("copy");

    assert_eq!(copied.size, 3000);
    assert!(cluster.has_entry(1, "target") && !cluster.has_entry(0, "target"), "the pool that is rebalanced takes no new object");
    assert!(cluster.has_entry(0, "source"), "the source stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_has_no_data_to_write_is_an_invalid_argument() {
    let cluster = Cluster::start_unversioned("pg-copy-no-reader", 2).await;
    cluster.put_in(0, "source", &payload(100), ObjectOptions::default()).await;
    let mut spec = spec_of(&cluster, "source", "target", (ObjectOptions::default(), ObjectOptions::default()), false).await;
    spec.src_info.put_obj_reader = None;

    let refused = cluster.objects().copy_object(&Ctx::background(), spec).await.expect_err("no reader");

    assert!(s3lite_errkit::find::<_, s3lite_services::cmd::RequestError>(&refused).is_some(), "{refused:#}");
    assert!(!cluster.has_entry(0, "target") && !cluster.has_entry(1, "target"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_copy_of_an_object_onto_itself_changes_it_in_the_pool_that_holds_it() {
    let cluster = Cluster::start_unversioned("pg-copy-in-place", 2).await;
    cluster.put_in(1, "o", &payload(500), ObjectOptions::default()).await;
    let mut spec = spec_of(&cluster, "o", "o", (ObjectOptions::default(), ObjectOptions::default()), true).await;
    spec.src_info.user_defined.insert("x-amz-meta-color".to_string(), "green".to_string());

    cluster.objects().copy_object(&Ctx::background(), spec).await.expect("copy");

    assert_eq!(cluster.info("o", "").await.expect("object").user_defined.get("x-amz-meta-color").map(String::as_str), Some("green"));
    assert!(cluster.has_entry(1, "o") && !cluster.has_entry(0, "o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_copy_into_a_new_version_references_the_data_of_the_source_version() {
    let cluster = Cluster::start("pg-copy-version", 2).await;
    cluster.put_version(1, "o", V1, 200).await;
    let src_opts = ObjectOptions { version_id: V1.to_string(), ..Default::default() };
    let spec = spec_of(&cluster, "o", "o", (src_opts, ObjectOptions { versioned: true, ..Default::default() }), true).await;

    let copied = cluster.objects().copy_object(&Ctx::background(), spec).await.expect("copy");

    assert_ne!(copied.version_id, V1, "a new version");
    assert!(cluster.holds(1, "o", V1).await && cluster.holds(1, "o", &copied.version_id).await && !cluster.has_entry(0, "o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_plan_of_a_copy_names_the_pool_of_the_source_when_the_copy_changes_the_object_in_place() {
    let cluster = Cluster::start("pg-copy-plan", 2).await;
    cluster.put_version(1, "o", V1, 200).await;
    let ctx = Ctx::background();
    let in_place = |version: &str| ObjectOptions { version_id: version.to_string(), versioned: true, ..Default::default() };

    let spec = spec_of(&cluster, "o", "o", (in_place(V1), in_place(V1)), true).await;
    let plan = cluster.objects().prepare_copy_object(&ctx, spec).await.expect("plan");
    assert_eq!((plan.pool_idx, plan.rewrite), (1, false), "the addressed version is changed where it is");

    // the version of a pool that takes no new data is referenced from the pool that does: the data is rewritten
    crate::rebalance::arm_pool(&cluster, 1).await;
    let spec = spec_of(&cluster, "o", "o", (in_place(V1), ObjectOptions { versioned: true, ..Default::default() }), true).await;
    let plan = cluster.objects().prepare_copy_object(&ctx, spec).await.expect("plan");
    assert_eq!((plan.pool_idx, plan.rewrite), (0, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_plan_of_a_copy_of_a_missing_source_or_into_an_invalid_name_is_an_error() {
    let cluster = Cluster::start("pg-copy-plan-errors", 2).await;
    cluster.put_version(1, "o", V1, 200).await;
    let ctx = Ctx::background();
    let mut spec = spec_of(&cluster, "o", "o", (ObjectOptions { version_id: V1.to_string(), ..Default::default() }, ObjectOptions { versioned: true, ..Default::default() }), true).await;

    spec.src_opts.version_id = V3.to_string();
    let missing = cluster.objects().prepare_copy_object(&ctx, CopySpec { src_info: spec.src_info.clone(), src_opts: spec.src_opts.clone(), dst_opts: spec.dst_opts.clone(), ..spec }).await;
    assert!(missing.is_err(), "a source version that is not there");

    let invalid = cluster.objects().prepare_copy_object(&ctx, CopySpec { dst_object: "", ..spec_of(&cluster, "o", "o", (ObjectOptions { version_id: V1.to_string(), ..Default::default() }, ObjectOptions::default()), true).await }).await.expect_err("invalid name");
    assert!(s3lite_errkit::find::<_, ObjectNameInvalid>(&invalid).is_some(), "{invalid:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_copy_that_reconciles_a_replica_keeps_one_copy_with_the_merged_tags() {
    let cluster = Cluster::start("pg-copy-reconcile", 2).await;
    let tagged = |tags: &str| ObjectOptions { user_defined: [("X-Amz-Tagging".to_string(), tags.to_string())].into_iter().collect(), ..Default::default() };
    cluster.put_in(0, "o", b"data", ObjectOptions { m_time: Cluster::ago(300), ..Cluster::version_options(V1, 300) }).await;
    cluster.put_in(1, "o", b"data", ObjectOptions { user_defined: tagged("a=1").user_defined, ..Cluster::version_options(V1, 100) }).await;
    let ids = ObjectOptions { version_id: V1.to_string(), versioned: true, ..Default::default() };
    let mut spec = spec_of(&cluster, "o", "o", (ids.clone(), ObjectOptions { replica_lock_reconcile: true, ..ids }), true).await;
    spec.src_info.user_defined = tagged("a=1").user_defined;

    cluster.objects().copy_object(&Ctx::background(), spec).await.expect("copy");

    let holders = [cluster.holds(0, "o", V1).await, cluster.holds(1, "o", V1).await];
    assert_eq!(holders.iter().filter(|held| **held).count(), 1, "the older copy is retired: {holders:?}");
    assert_eq!(tags_in(&cluster.info("o", V1).await.expect("copy")), "a=1");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unversioned_delete_that_meets_a_copy_that_cannot_be_read_fails_and_deletes_nothing() {
    let cluster = Cluster::start_unversioned("pg-delete-copy-unreadable", 2).await;
    cluster.put_null(0, "o", 200).await;
    cluster.put_null(1, "o", 100).await;
    for drive in 0..3 {
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive));
        cluster.faults.inject(Rule::failing(Op::ReadXl, drive));
    }

    let refused = cluster.delete("o", ObjectOptions::default()).await.expect_err("a copy cannot be read");

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&refused).is_some(), "{refused:#}");
    cluster.faults.clear();
    assert!(cluster.has_entry(0, "o") && cluster.has_entry(1, "o"), "no copy is deleted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_reconciles_a_replica_retires_the_older_copy_of_its_destination_in_the_other_pool() {
    let cluster = Cluster::start_unversioned("pg-copy-retires", 2).await;
    cluster.put_in(0, "source", &payload(300), ObjectOptions::default()).await;
    cluster.put_null(0, "target", 300).await;
    cluster.put_null(1, "target", 100).await;
    let mut spec = spec_of(&cluster, "source", "target", (ObjectOptions::default(), ObjectOptions { replica_lock_reconcile: true, ..Default::default() }), false).await;
    // another owner of the reader makes the copy of the data private
    let keep = spec.src_info.put_obj_reader.clone();
    spec.src_info.user_defined.insert("x-amz-meta-from".to_string(), "source".to_string());

    cluster.objects().copy_object(&Ctx::background(), spec).await.expect("copy");

    drop(keep);
    assert_eq!(usize::from(cluster.has_entry(0, "target")) + usize::from(cluster.has_entry(1, "target")), 1, "the destination is kept in one pool");
    assert_eq!(cluster.info("target", "").await.expect("target").size, 300);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_plan_of_an_in_place_copy_of_an_object_that_does_not_exist_is_an_error() {
    let cluster = Cluster::start("pg-copy-plan-absent", 2).await;
    let version = ObjectOptions { version_id: V1.to_string(), versioned: true, ..Default::default() };
    let spec = CopySpec { src_bucket: BUCKET, src_object: "ghost", dst_bucket: BUCKET, dst_object: "ghost", src_info: ObjectInfo { metadata_only: true, ..Default::default() }, src_opts: version.clone(), dst_opts: version };

    let absent = cluster.objects().prepare_copy_object(&Ctx::background(), spec).await.expect_err("no object");

    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&absent).is_some() || s3lite_errkit::find::<_, VersionNotFound>(&absent).is_some(), "{absent:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_expiry_of_a_version_that_the_rule_does_not_expire_yet_is_refused() {
    let cluster = Cluster::start("pg-batch-expiry-refused", 2).await;
    cluster.set_lifecycle(&crate::fixture::expire_noncurrent_after_a_day("rule")).await;
    cluster.put_version(0, "o", V1, 20).await;
    cluster.put_version(0, "o", V2, 10).await;
    let options = ObjectOptions { versioned: true, expiration: s3lite_ports::cmd::ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };

    let (_, errs) = batch(&cluster, vec![named("o", V1)], options).await;

    assert!(errs[0].is_some(), "the version became noncurrent seconds ago: {errs:?}");
    assert!(cluster.holds(0, "o", V1).await, "nothing is deleted");
}
