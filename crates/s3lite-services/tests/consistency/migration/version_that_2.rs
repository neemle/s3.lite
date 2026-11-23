use s3lite_services::cmd::{BUCKET_LIFECYCLE_CONFIG, ErasureServerPools, PoolDecommissionControl, PoolDecommissionInfo};
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, V3, delete_of, expire_noncurrent_after_a_day};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef};
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use s3lite_testkit::services_server::reader_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use crate::migration::constants::DAY;
use crate::migration::version_that::{after_the_move_of, boxed, decommission_first_pool, expiring_node};

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_a_rule_no_longer_selects_when_the_move_is_done_is_not_expired() {
    let cluster = Cluster::start("cons-decom-rule-stops-applying", 2).await;
    cluster.set_lifecycle(r#"<LifecycleConfiguration><Rule><ID>tagged</ID><Status>Enabled</Status><Filter><Tag><Key>stage</Key><Value>cold</Value></Tag></Filter><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>"#).await;
    let tagged = |version_id: &str, age: u64| ObjectOptions { user_defined: [("X-Amz-Tagging".to_string(), "stage=cold".to_string())].into_iter().collect(), ..Cluster::version_options(version_id, age) };
    cluster.put_in(0, "x", b"first", tagged(V1, 20 * DAY)).await;
    cluster.put_in(0, "x", b"second", tagged(V2, 10 * DAY)).await;
    let objects = cluster.objects().clone();
    cluster.faults.inject(after_the_move_of(&cluster, "x", move || {
        let objects = objects.clone();
        boxed(async move {
            let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("pools");
            let options = ObjectOptions { versioned: true, version_id: V1.to_string(), no_lock: true, ..Default::default() };
            pools.server_pools[0].put_object_tags(ObjectRef::new(BUCKET, "x"), "stage=warm", options).await.expect("the tag changes");
        })
    }));

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed, "the version is not expired and not purged, so the pool is not empty: {info:?}");
    assert!(cluster.holds(0, "x", V1).await, "the version whose tag changed is still there");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_in_the_warm_tier_that_a_lifecycle_rule_expires_is_expired_and_not_moved() {
    let cluster = Cluster::start("cons-decom-expiry-tiered", 2).await;
    crate::tiers::register_tier(&cluster);
    cluster.set_lifecycle(&expire_noncurrent_after_a_day("expire")).await;
    let old = cluster.put_version(0, "x", V1, 20 * DAY).await;
    crate::tiers::transition_in(&cluster, 0, "x", &old).await;
    cluster.put_version(0, "x", V2, 10 * DAY).await;

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(!cluster.holds(0, "x", V1).await && !cluster.holds(1, "x", V1).await, "the expired version is gone");
    assert!(cluster.holds(1, "x", V2).await);
}

/// A rule that runs `action` once, when the walk is about to retire the source of the object: the other pool holds the
/// complete copy, and the first drive of the first pool is read once more.
fn when_the_source_is_retired(cluster: &Cluster, object: &str, action: impl Fn() -> futures::future::BoxFuture<'static, ()> + Send + Sync + 'static) -> Rule {
    let paths = cluster.drive_paths();
    let committed: Vec<std::path::PathBuf> = (DRIVES..2 * DRIVES).map(|drive| std::path::Path::new(&paths[drive]).join(BUCKET).join(object).join("xl.meta")).collect();
    let ran = Arc::new(AtomicBool::new(false));
    let action = Arc::new(action);
    let hook: DriveHook = Arc::new(move |_drive| {
        let (committed, ran, action) = (committed.clone(), ran.clone(), action.clone());
        Box::pin(async move {
            if committed.iter().all(|path| path.exists()) && !ran.swap(true, Ordering::SeqCst) {
                action().await;
            }
        })
    });
    Rule { count: usize::MAX, ..Rule::answering_late(Op::ReadVersion, 0, hook) }
}

/// A node whose first pool holds the version V1 of "w", which is about to move.
async fn node_with_a_version_to_move(tag: &str) -> Cluster {
    let cluster = Cluster::start(tag, 2).await;
    cluster.put_version(0, "w", V1, 300).await;
    cluster
}

#[tokio::test(flavor = "multi_thread")]
async fn a_moved_version_that_vanished_from_the_other_pool_keeps_its_source() {
    let cluster = node_with_a_version_to_move("cons-decom-destination-gone").await;
    let objects = cluster.objects().clone();
    cluster.faults.inject(when_the_source_is_retired(&cluster, "w", move || {
        let objects = objects.clone();
        boxed(async move {
            let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("pools");
            let options = ObjectOptions { versioned: true, version_id: V1.to_string(), no_lock: true, ..Default::default() };
            pools.server_pools[1].delete_object(&Ctx::background(), BUCKET, "w", options).await.expect("the moved copy is deleted");
        })
    }));

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed, "the source is the only copy left and must stay: {info:?}");
    assert!(cluster.holds(0, "w", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_a_client_deleted_from_the_source_after_it_moved_needs_no_retirement() {
    let cluster = node_with_a_version_to_move("cons-decom-source-gone").await;
    let objects = cluster.objects().clone();
    cluster.faults.inject(after_the_move_of(&cluster, "w", move || {
        let objects = objects.clone();
        boxed(async move {
            let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("pools");
            let options = ObjectOptions { versioned: true, version_id: V1.to_string(), no_lock: true, ..Default::default() };
            pools.server_pools[0].delete_object(&Ctx::background(), BUCKET, "w", options).await.expect("the source copy is deleted");
        })
    }));

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(cluster.holds(1, "w", V1).await && !cluster.has_entry(0, "w"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_cannot_be_deleted_stays_and_fails_the_decommission() {
    let cluster = node_with_a_version_to_move("cons-decom-source-undeletable").await;
    let faults = cluster.faults.clone();
    cluster.faults.inject(when_the_source_is_retired(&cluster, "w", move || {
        for drive in 0..DRIVES {
            faults.inject(Rule::failing(Op::DeleteVersion, drive));
        }
        boxed(async {})
    }));

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed, "{info:?}");
    cluster.faults.clear();
    assert!(cluster.holds(0, "w", V1).await && cluster.holds(1, "w", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_that_cannot_be_read_when_the_expiry_looks_for_the_version_fails_the_expiry() {
    let cluster = expiring_node("cons-decom-expiry-unreadable").await;
    let faults = cluster.faults.clone();
    cluster.faults.inject(after_the_move_of(&cluster, "x", move || {
        for drive in 0..3 {
            faults.inject(Rule::failing(Op::ReadVersion, drive));
        }
        boxed(async {})
    }));

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed, "{info:?}");
    cluster.faults.clear();
    assert!(cluster.holds(0, "x", V1).await && cluster.holds(0, "x", V2).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_that_is_canceled_while_a_version_moves_does_not_retire_the_source() {
    let cluster = node_with_a_version_to_move("cons-decom-canceled").await;
    let objects = cluster.objects().clone();
    cluster.faults.inject(after_the_move_of(&cluster, "w", move || {
        let objects = objects.clone();
        boxed(async move {
            let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("pools");
            pools.decommission_cancel(&Ctx::background(), 0).await.expect("the decommission is canceled");
        })
    }));

    let info = decommission_first_pool(&cluster).await;

    assert!(info.canceled, "{info:?}");
    assert!(cluster.holds(0, "w", V1).await, "the source is not retired");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_that_only_has_a_free_version_left_is_cleared_from_the_decommissioned_pool() {
    let cluster = Cluster::start("cons-decom-free-version", 2).await;
    crate::tiers::register_tier(&cluster);
    let written = cluster.put_version(0, "o", V1, 300).await;
    crate::tiers::transition_in(&cluster, 0, "o", &written).await;
    cluster.delete("o", delete_of(V1)).await.expect("the delete");
    assert!(cluster.has_entry(0, "o"), "the free version of the tier object is all that is left");

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(!cluster.has_entry(0, "o") && !cluster.has_entry(1, "o"), "the free version is not moved");
}

#[tokio::test(flavor = "multi_thread")]
async fn in_an_unversioned_bucket_an_object_that_a_lifecycle_rule_expires_is_expired_and_not_moved() {
    let cluster = Cluster::start_unversioned("cons-decom-an_unversioned_bucket", 2).await;
    cluster.set_lifecycle(r#"<LifecycleConfiguration><Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#).await;
    cluster.put_in(0, "old", b"expired data", ObjectOptions { m_time: Cluster::ago(20 * DAY), ..Default::default() }).await;
    cluster.put_in(0, "fresh", b"fresh data", ObjectOptions { m_time: Cluster::ago(100), ..Default::default() }).await;

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(!cluster.holds(0, "old", "").await && !cluster.holds(1, "old", "").await, "the expired object is gone");
    assert!(cluster.holds(1, "fresh", "").await, "the other object is moved");
}
