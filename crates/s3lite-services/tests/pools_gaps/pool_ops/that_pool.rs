use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, V3, compliance_lock, payload, precondition};
use crate::warm::register_tier;
use s3lite_services::admin_types::HealOpts;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{CopySpec, ObjectOptions, ObjectRef, TransitionOptions};
use s3lite_services::cmd::PoolDecommissionInfo;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::reader_of;
use s3lite_types::cmd::{
    InsufficientWriteQuorum, ObjectInfo, ObjectLocked, ObjectNameInvalid, ObjectNotFound,
    PreConditionFailed, VersionNotFound, is_data_movement_over_write_err,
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

pub(super) fn tags_in(info: &ObjectInfo) -> String {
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
