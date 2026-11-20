//! The delete of one erasure set looks the version up before it removes it: what it does when the object cannot be read, when
//! the version is absent, and what an expiry of the lifecycle rules must prove (the rule, the restored copy, the version as it
//! is now) before anything goes.
use crate::bed::{DAY, break_reads, heal_queue, is_a, set_of};
use crate::fixture::{BUCKET, Cluster, V1, V2, V3, delete_of, expire_noncurrent_after_a_day};
use s3lite_ports::cmd::{ExpirationOptions, ObjectOptions, TransitionOptions};
use s3lite_services::cmd::LifecycleError;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::{InsufficientWriteQuorum, ObjectNotFound, VersionNotFound};

fn expiry() -> ExpirationOptions {
    ExpirationOptions { expire: true, ..Default::default() }
}

fn restored_copy() -> TransitionOptions {
    TransitionOptions { expire_restored: true, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_on_a_bucket_without_lifecycle_rules_is_refused_and_a_restored_copy_is_reported_absent() {
    let cluster = Cluster::start("od-no-rules", 1).await;
    cluster.put_version(0, "o", V1, 100).await;
    let set = set_of(&cluster, 0);

    let plain = set.delete_object(BUCKET, "o", ObjectOptions { expiration: expiry(), ..delete_of(V1) }).await.expect_err("no rule expires the version");
    assert!(is_a::<LifecycleError>(&plain), "{plain:#}");

    let restored_version = set.delete_object(BUCKET, "o", ObjectOptions { expiration: expiry(), transition: restored_copy(), ..delete_of(V1) }).await.expect_err("no restored copy to expire");
    assert!(is_a::<VersionNotFound>(&restored_version), "the restored copy of a version is reported as an absent version: {restored_version:#}");

    let restored_object = set.delete_object(BUCKET, "o", ObjectOptions { expiration: expiry(), transition: restored_copy(), ..Default::default() }).await.expect_err("no restored copy to expire");
    assert!(is_a::<ObjectNotFound>(&restored_object), "without a version it is reported as an absent object: {restored_object:#}");

    assert!(cluster.holds(0, "o", V1).await, "nothing was removed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_that_cannot_read_the_object_removes_an_unversioned_one_blindly_and_refuses_the_others() {
    let cluster = Cluster::start_unversioned("od-blind", 1).await;
    cluster.put_null(0, "plain", 100).await;
    cluster.put_null(0, "versioned", 100).await;
    let set = set_of(&cluster, 0);
    let queued = heal_queue(set.deps.heal);
    break_reads(&cluster, 0);

    set.delete_object(BUCKET, "plain", ObjectOptions::default()).await.expect("the drives take the delete without a read of the version: the write quorum is there");
    assert!(queued.lock().is_empty(), "every drive took the delete: nothing to heal");

    let refused = set.delete_object(BUCKET, "versioned", ObjectOptions { versioned: true, ..Default::default() }).await.expect_err("a versioned bucket needs the version to add a marker to");
    assert!(is_a::<InsufficientWriteQuorum>(&refused), "{refused:#}");
    assert!(queued.lock().iter().any(|operation| operation.object == "versioned"), "the object is queued for the heal of the drives that could not be read");

    cluster.faults.clear();
    assert!(!cluster.holds(0, "plain", "").await, "the blind delete removed the object");
    assert!(cluster.holds(0, "versioned", "").await, "the refused delete changed nothing");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_checked_or_restored_expiry_and_a_protected_overwrite_are_not_deleted_blindly() {
    let cluster = Cluster::start_unversioned("od-blind-expiry", 1).await;
    cluster.set_lifecycle(&expire_noncurrent_after_a_day("rule")).await;
    cluster.put_null(0, "o", 100).await;
    let set = set_of(&cluster, 0);
    let queued = heal_queue(set.deps.heal);
    break_reads(&cluster, 0);
    let variants = [
        ("restored copy", ObjectOptions { expiration: expiry(), transition: restored_copy(), ..Default::default() }),
        ("checked expiry", ObjectOptions { expiration: ExpirationOptions { expire: true, checked_all_pools: true, ..Default::default() }, version_id: V1.to_string(), ..Default::default() }),
        ("protected overwrite", ObjectOptions { refuse_locked_overwrite: true, ..Default::default() }),
    ];

    for (what, options) in variants {
        let before = queued.lock().len();
        let refused = set.delete_object(BUCKET, "o", options).await.expect_err(what);
        assert!(is_a::<InsufficientWriteQuorum>(&refused), "{what}: {refused:#}");
        assert_eq!(queued.lock().len(), before + 1, "{what}: queued for the heal");
    }

    cluster.faults.clear();
    assert!(cluster.holds(0, "o", "").await, "none of them removed the object");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_purge_of_a_version_that_the_drives_cannot_prove_absent_is_refused_and_queued_for_the_heal() {
    let cluster = Cluster::start("od-purge-absent", 1).await;
    cluster.put_version(0, "o", V1, 100).await;
    let set = set_of(&cluster, 0);
    let queued = heal_queue(set.deps.heal);

    let gone = set.delete_object(BUCKET, "o", delete_of(V3)).await.expect_err("the version was never there");
    assert!(is_a::<VersionNotFound>(&gone), "every drive says that the version is absent: {gone:#}");
    assert!(queued.lock().is_empty(), "nothing to heal");

    // The lookup and the proof of the absence read the drives once each: the proof is the second read.
    let reads = cluster.calls_during(0, Op::ReadVersion, set.delete_object(BUCKET, "o", delete_of(V3))).await;
    for drive in 0..2 {
        cluster.faults.inject(Rule::failing(Op::ReadVersion, drive).after(reads - 1));
    }
    let unproven = set.delete_object(BUCKET, "o", delete_of(V3)).await.expect_err("two drives cannot tell");
    assert!(is_a::<InsufficientWriteQuorum>(&unproven), "fewer than a majority of the drives prove the version absent: {unproven:#}");
    assert!(queued.lock().iter().any(|operation| operation.object == "o"), "the object is queued for the heal");
    cluster.faults.clear();
    assert!(cluster.holds(0, "o", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_expiry_of_a_restored_copy_needs_a_stored_version_whose_restore_deadline_has_passed() {
    let cluster = Cluster::start("od-restored", 1).await;
    cluster.set_lifecycle(&expire_noncurrent_after_a_day("rule")).await;
    cluster.put_version(0, "o", V1, 100).await;
    let set = set_of(&cluster, 0);
    let restored_expiry = |version_id: &str| ObjectOptions { expiration: expiry(), transition: restored_copy(), ..delete_of(version_id) };

    let absent = set.delete_object(BUCKET, "o", ObjectOptions { delete_marker: true, ..restored_expiry(V3) }).await.expect_err("a queued restore of a version that is gone");
    assert!(is_a::<VersionNotFound>(&absent), "a version that is not stored never authorizes the cleanup: {absent:#}");

    let marker = cluster.marker_in(0, "o", 50).await;
    let on_marker = set.delete_object(BUCKET, "o", restored_expiry(&marker.version_id)).await.expect_err("a delete marker has no restored copy");
    assert!(is_a::<VersionNotFound>(&on_marker), "{on_marker:#}");

    let not_restored = set.delete_object(BUCKET, "o", restored_expiry(V1)).await.expect_err("the version was never restored");
    assert!(is_a::<LifecycleError>(&not_restored), "its restore deadline is not there: {not_restored:#}");

    let without_rules = set.delete_object(BUCKET, "o", ObjectOptions { expiration: ExpirationOptions::default(), transition: restored_copy(), ..delete_of(V1) }).await.expect_err("no rules were loaded for a delete that is no expiry");
    assert!(is_a::<LifecycleError>(&without_rules), "{without_rules:#}");

    cluster.break_pool(0, Op::ReadXl);
    let unreadable = set.delete_object(BUCKET, "o", restored_expiry(V1)).await.expect_err("the generation of the version cannot be read");
    assert!(is_a::<LifecycleError>(&unreadable), "a failed read of the generation never authorizes the cleanup: {unreadable:#}");
    cluster.faults.clear();
    assert!(cluster.holds(0, "o", V1).await, "none of them removed the version");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_removes_a_version_only_while_the_rules_still_apply_to_it_as_it_is_now() {
    let cluster = Cluster::start("od-still-due", 1).await;
    cluster.set_lifecycle(&expire_noncurrent_after_a_day("rule")).await;
    cluster.put_version(0, "o", V1, 20 * DAY).await;
    cluster.put_version(0, "o", V2, 10 * DAY).await;
    let set = set_of(&cluster, 0);

    let current = set.delete_object(BUCKET, "o", ObjectOptions { expiration: expiry(), ..delete_of(V2) }).await.expect_err("the current version is no noncurrent version");
    assert!(is_a::<LifecycleError>(&current), "{current:#}");
    assert!(cluster.holds(0, "o", V2).await);

    let noncurrent = set.delete_object(BUCKET, "o", ObjectOptions { expiration: expiry(), ..delete_of(V1) }).await.expect("a noncurrent version older than a day");
    assert_eq!(noncurrent.name, "o");
    assert!(!cluster.holds(0, "o", V1).await && cluster.holds(0, "o", V2).await);

    let marker = cluster.marker_in(0, "o", 5).await;
    assert!(cluster.info("o", "").await.is_err(), "the marker hides the object");
    set.delete_object(BUCKET, "o", ObjectOptions { expiration: expiry(), ..delete_of(&marker.version_id) }).await.expect("the marker that the lookup reports as an error is not judged by the rules");
    assert_eq!(cluster.info("o", "").await.expect("the object is visible again").version_id, V2, "the marker is gone");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_that_the_pools_checked_is_judged_by_the_protection_they_approved_and_not_by_the_age_again() {
    let cluster = Cluster::start("od-checked", 1).await;
    cluster.set_lifecycle(&expire_noncurrent_after_a_day("rule")).await;
    cluster.put_version(0, "o", V1, 20 * DAY).await;
    cluster.put_version(0, "o", V2, 10 * DAY).await;
    cluster.put_version(0, "fresh", V1, 100).await;
    cluster.put_version(0, "fresh", V2, 50).await;
    let set = set_of(&cluster, 0);
    let checked = ExpirationOptions { expire: true, checked_all_pools: true, ..Default::default() };

    set.delete_object(BUCKET, "o", ObjectOptions { expiration: checked.clone(), ..delete_of(V1) }).await.expect("nothing protects the version the pools approved");
    assert!(!cluster.holds(0, "o", V1).await);

    // The age was decided by the pools: the set does not judge the version by it again.
    set.delete_object(BUCKET, "fresh", ObjectOptions { expiration: checked.clone(), ..delete_of(V1) }).await.expect("a checked expiry of a version of any age");
    assert!(!cluster.holds(0, "fresh", V1).await);

    // Without a version ID the expiry is no version expiry and no protection is checked.
    let marker = set.delete_object(BUCKET, "o", ObjectOptions { expiration: checked, versioned: true, ..Default::default() }).await.expect("an unaddressed delete");
    assert!(marker.delete_marker, "{marker:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_that_moves_data_removes_the_named_version_without_adding_a_marker() {
    let cluster = Cluster::start("od-data-movement", 1).await;
    cluster.put_version(0, "o", V1, 100).await;
    cluster.put_version(0, "o", V2, 50).await;
    let set = set_of(&cluster, 0);

    set.delete_object(BUCKET, "o", ObjectOptions { data_movement: true, no_audit_log: true, ..delete_of(V1) }).await.expect("the source copy of a moved version goes");

    assert!(!cluster.holds(0, "o", V1).await && cluster.holds(0, "o", V2).await);
    assert_eq!(cluster.info("o", "").await.expect("latest").version_id, V2, "no marker was added");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_checked_expiry_is_refused_for_a_version_that_object_lock_protects() {
    let cluster = Cluster::start("od-checked-locked", 1).await;
    let locked = "locked";
    cluster.server.make_bucket_with(locked, s3lite_ports::cmd::MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() }).await;
    let metadata = cluster.server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    metadata.update(&s3lite_ctx::Ctx::background(), locked, s3lite_services::cmd::BUCKET_LIFECYCLE_CONFIG, expire_noncurrent_after_a_day("rule").into_bytes()).await.expect("lifecycle configuration");
    let set = set_of(&cluster, 0);
    let write = |version_id: &'static str, age: u64, user_defined| {
        let set = set.clone();
        async move {
            let options = ObjectOptions { user_defined, ..Cluster::version_options(version_id, age) };
            set.put_object(locked, "o", &mut s3lite_testkit::services_server::reader_of(b"data"), options).await.expect("version")
        }
    };
    write(V1, 20 * DAY, crate::fixture::compliance_lock()).await;
    write(V2, 10 * DAY, Default::default()).await;
    let checked = ExpirationOptions { expire: true, checked_all_pools: true, ..Default::default() };

    let refused = set.delete_object(locked, "o", ObjectOptions { expiration: checked, ..delete_of(V1) }).await.expect_err("the version is under a retention that has not run out");
    assert!(is_a::<LifecycleError>(&refused), "{refused:#}");
    let kept = set.get_object_info(locked, "o", ObjectOptions { version_id: V1.to_string(), ..Default::default() }).await;
    assert!(kept.is_ok(), "the protected version stays: {kept:?}");
}
