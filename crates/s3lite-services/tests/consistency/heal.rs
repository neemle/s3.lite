//! A heal of an object on a node with several pools runs under the lock that writers of the object take, in every pool.
use crate::fixture::{BUCKET, Cluster, DRIVES, V1};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectRef;
use s3lite_services::admin_types::HealOpts;
use s3lite_types::cmd::{ObjectNotFound, VersionNotFound};
use std::time::Duration;

/// Removes the entry of the object from one drive of the pool, so that the drive needs a heal.
fn lose_entry(cluster: &Cluster, pool: usize, drive: usize, object: &str) -> std::path::PathBuf {
    let directory = std::path::Path::new(&cluster.drive_paths()[pool * DRIVES + drive]).join(BUCKET).join(object);
    std::fs::remove_dir_all(&directory).expect("the object is on the drive");
    directory
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_repairs_the_object_of_one_pool_and_the_pools_without_it_do_not_fail_it() {
    let cluster = Cluster::start("cons-heal", 2).await;
    cluster.put_null(1, "o", 100).await;
    let lost = lose_entry(&cluster, 1, 2, "o");

    let (item, error) = cluster.objects().heal_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), "", HealOpts::default()).await;

    assert!(error.is_none(), "{error:?}");
    assert_eq!((item.bucket.as_str(), item.object.as_str()), (BUCKET, "o"));
    assert!(lost.join("xl.meta").exists(), "the drive has its entry again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_of_one_version_repairs_that_version() {
    let cluster = Cluster::start("cons-heal-version", 2).await;
    cluster.put_version(0, "o", V1, 100).await;
    let lost = lose_entry(&cluster, 0, 1, "o");

    let (item, error) = cluster.objects().heal_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), V1, HealOpts::default()).await;

    assert!(error.is_none(), "{error:?}");
    assert_eq!(item.object, "o");
    assert!(lost.join("xl.meta").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_that_asks_for_no_lock_repairs_the_object_without_taking_it() {
    let cluster = Cluster::start("cons-heal-no-lock", 2).await;
    cluster.put_null(0, "o", 100).await;
    let lost = lose_entry(&cluster, 0, 3, "o");
    // A writer holds the object: only a heal that takes no lock is not held up.
    let lock = cluster.objects().new_ns_lock(BUCKET, &["o"]);
    let timeout = s3lite_services::domain::kernel::dynamic_timeouts::new_dynamic_timeout(Duration::from_secs(30), Duration::from_secs(30));
    let held = lock.get_lock(&Ctx::background(), &timeout).await.expect("lock");

    let options = HealOpts { no_lock: true, ..Default::default() };
    let (_, error) = cluster.objects().heal_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), "", options).await;
    lock.unlock_exclusive(held);

    assert!(error.is_none(), "{error:?}");
    assert!(lost.join("xl.meta").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_that_cannot_get_the_lock_of_the_object_fails_and_repairs_nothing() {
    let cluster = Cluster::start("cons-heal-locked", 2).await;
    cluster.put_null(0, "o", 100).await;
    let lost = lose_entry(&cluster, 0, 0, "o");
    let lock = cluster.objects().new_ns_lock(BUCKET, &["o"]);
    let timeout = s3lite_services::domain::kernel::dynamic_timeouts::new_dynamic_timeout(Duration::from_secs(30), Duration::from_secs(30));
    let held = lock.get_lock(&Ctx::background(), &timeout).await.expect("lock");

    let ctx = Ctx::background().with_timeout(Duration::from_millis(500));
    let (_, error) = cluster.objects().heal_object(&ctx, ObjectRef::new(BUCKET, "o"), "", HealOpts::default()).await;
    lock.unlock_exclusive(held);

    assert!(error.is_some(), "the lock was not obtained");
    assert!(!lost.exists(), "nothing was repaired");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_of_an_object_that_no_pool_holds_names_it_in_a_not_found_answer() {
    let cluster = Cluster::start("cons-heal-absent", 2).await;
    cluster.put_null(0, "other", 100).await;

    let (item, error) = cluster.objects().heal_object(&Ctx::background(), ObjectRef::new(BUCKET, "absent"), "", HealOpts::default()).await;
    let error = error.expect("absent");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&error).is_some(), "{error:#}");
    assert_eq!((item.bucket.as_str(), item.object.as_str()), (BUCKET, "absent"));

    let (item, error) = cluster.objects().heal_object(&Ctx::background(), ObjectRef::new(BUCKET, "absent"), V1, HealOpts::default()).await;
    let error = error.expect("absent");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&error).is_some(), "{error:#}");
    assert_eq!(item.version_id, V1);
}
