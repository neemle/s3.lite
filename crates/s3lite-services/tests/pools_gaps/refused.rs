//! The calls of the pool layer that need a lock someone else holds, or arguments the layer refuses: each ends with an error
//! instead of waiting, and the object stays as it was.
use crate::fixture::{BUCKET, Cluster, payload, precondition};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::*;
use s3lite_services::admin_types;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::reader_of;
use s3lite_types::cmd::{CompletePart, FileInfo};
use std::time::Duration;

/// A request that gives up after this long.
fn short() -> Ctx {
    Ctx::background().with_timeout(Duration::from_millis(400))
}

async fn started(cluster: &Cluster, object: &str) -> String {
    cluster.objects().new_multipart_upload(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.expect("an upload").upload_id
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_cannot_be_made_or_removed_while_its_name_or_its_metadata_is_locked() {
    let cluster = Cluster::start("pg3-bucket-locks", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let timeout = &pools.deps.operation_timeout;
    let name_lock = pools.new_ns_lock(pools.sys().tmp(), &["fresh.lck"]);
    let held = name_lock.get_lock(&ctx, timeout).await.expect("the name is free");
    assert!(pools.make_bucket(&short(), "fresh", MakeBucketOptions::default()).await.is_err(), "the name of the bucket is locked");
    assert!(pools.delete_bucket(&short(), "fresh", DeleteBucketOptions::default()).await.is_err());
    name_lock.unlock_exclusive(held);

    let metadata_path = format!("buckets/{}/metadata.lock", "fresh");
    let metadata_lock = pools.new_ns_lock(pools.sys().meta(), &[metadata_path.as_str()]);
    let held = metadata_lock.get_lock(&ctx, timeout).await.expect("the metadata of the bucket is free");
    assert!(pools.make_bucket(&short(), "fresh", MakeBucketOptions::default()).await.is_err(), "the metadata of the bucket is locked");
    metadata_lock.unlock_exclusive(held);
    cluster.server.make_bucket("kept").await;
    let kept_path = format!("buckets/{}/metadata.lock", "kept");
    let kept_lock = pools.new_ns_lock(pools.sys().meta(), &[kept_path.as_str()]);
    let held = kept_lock.get_lock(&ctx, timeout).await.expect("free");
    assert!(pools.delete_bucket(&short(), "kept", DeleteBucketOptions::default()).await.is_err());
    kept_lock.unlock_exclusive(held);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_under_the_system_directory_is_made_with_its_metadata_and_a_failing_save_fails_it() {
    let cluster = Cluster::start("pg3-system-bucket", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let first = format!("{}-scratch", pools.sys().meta());
    pools.make_bucket(&ctx, &first, MakeBucketOptions::default()).await.expect("a bucket of the system directory");
    for drive in 0..2 * crate::fixture::DRIVES {
        cluster.faults.inject(Rule::failing(Op::WriteAll, drive));
    }
    let second = format!("{}-second", pools.sys().meta());
    assert!(pools.make_bucket(&ctx, &second, MakeBucketOptions::default()).await.is_err(), "its metadata cannot be saved");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metadata_the_tags_and_the_transition_of_an_object_wait_for_its_lock_and_give_up() {
    let cluster = Cluster::start("pg3-object-locks", 2).await;
    cluster.put_in(0, "o", &payload(300), ObjectOptions::default()).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let object = ObjectRef::new(BUCKET, "o");
    // without a lock held: the metadata is written with the lock, and with the caller's lock
    pools.put_object_metadata(&ctx, BUCKET, "o", ObjectOptions::default()).await.expect("metadata with the lock");
    pools.put_object_metadata(&ctx, BUCKET, "o", ObjectOptions { no_lock: true, ..Default::default() }).await.expect("metadata without it");

    let lock = pools.new_ns_lock(BUCKET, &["o"]);
    let held = lock.get_lock(&ctx, &pools.deps.operation_timeout).await.expect("the object is free");
    assert!(pools.put_object_metadata(&short(), BUCKET, "o", ObjectOptions::default()).await.is_err());
    assert!(pools.transition_object(&short(), BUCKET, "o", ObjectOptions::default()).await.is_err());
    let removing = admin_types::HealOpts { remove: true, ..Default::default() };
    assert!(pools.check_abandoned_parts(&short(), BUCKET, "o", removing).await.is_err());
    let moved = pools.decom_tiered_object(&short(), object, FileInfo::default(), ObjectOptions::default()).await;
    assert!(moved.is_err(), "{moved:?}");
    lock.unlock_exclusive(held);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_parts_the_completion_and_the_abort_of_an_upload_wait_for_its_locks_and_give_up() {
    let cluster = Cluster::start("pg3-upload-locks", 2).await;
    let (pools, objects, ctx) = (cluster.pools(), cluster.objects(), Ctx::background());
    let id = started(&cluster, "multi").await;
    let upload = || UploadRef::new(BUCKET, "multi", &id);
    let part = PartRef { upload: upload(), part_id: 1 };
    let stored = objects.put_object_part(&ctx, part, reader_of(&payload(5000)), ObjectOptions::default()).await.expect("a part");
    let parts = vec![CompletePart { part_number: stored.part_number, e_tag: stored.e_tag.clone(), ..Default::default() }];

    let upload_lock = pools.upload_idns_lock(BUCKET, "multi", &id);
    let held = upload_lock.get_lock(&ctx, &pools.deps.operation_timeout).await.expect("the upload is free");
    let listed = objects.list_object_parts(&short(), upload(), PartsPage { part_number_marker: 0, max_parts: 10 }, ObjectOptions::default()).await;
    assert!(listed.is_err(), "{listed:?}");
    assert!(objects.get_multipart_info(&short(), upload(), ObjectOptions::default()).await.is_err());
    assert!(objects.abort_multipart_upload(&short(), upload(), ObjectOptions::default()).await.is_err());
    assert!(objects.complete_multipart_upload(&short(), upload(), parts.clone(), ObjectOptions::default()).await.is_err());
    upload_lock.unlock_exclusive(held);

    let object_lock = pools.new_object_ns_lock(BUCKET, "multi");
    let held = object_lock.get_lock(&ctx, &pools.deps.operation_timeout).await.expect("the object is free");
    assert!(objects.complete_multipart_upload(&short(), upload(), parts, ObjectOptions::default()).await.is_err(), "the object is locked");
    object_lock.unlock_exclusive(held);
    objects.abort_multipart_upload(&ctx, upload(), ObjectOptions::default()).await.expect("the upload is aborted when nobody holds a lock");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_of_a_node_of_one_pool_and_arguments_that_name_nothing_are_checked() {
    let cluster = Cluster::start("pg3-part-args", 1).await;
    let (objects, ctx) = (cluster.objects(), Ctx::background());
    let id = started(&cluster, "multi").await;
    let part = PartRef { upload: UploadRef::new(BUCKET, "multi", &id), part_id: 1 };
    objects.put_object_part(&ctx, part, reader_of(&payload(5000)), ObjectOptions::default()).await.expect("a part in a node of one pool");

    let wrong = PartRef { upload: UploadRef::new(BUCKET, "multi", "no-such-id!"), part_id: 1 };
    assert!(objects.put_object_part(&ctx, wrong, reader_of(&payload(10)), ObjectOptions::default()).await.is_err());
    let copy = |src: &'static str, dst: &'static str| CopySpec { src_bucket: BUCKET, src_object: src, dst_bucket: BUCKET, dst_object: dst, src_info: Default::default(), src_opts: Default::default(), dst_opts: Default::default() };
    assert!(objects.copy_object(&ctx, copy("", "d")).await.is_err(), "no source");
    assert!(objects.copy_object(&ctx, copy("s", "")).await.is_err(), "no destination");
    let part_copy = CopyPartSpec { copy: copy("", "multi"), upload_id: &id, part_id: 2, start_offset: 0, length: 0 };
    assert!(cluster.pools().copy_object_part(&ctx, part_copy).await.is_err());
    objects.abort_multipart_upload(&ctx, UploadRef::new(BUCKET, "multi", &id), ObjectOptions::default()).await.expect("abort");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_abort_of_an_upload_in_a_bucket_that_is_gone_is_refused() {
    let cluster = Cluster::start("pg3-abort-gone", 2).await;
    let (objects, ctx) = (cluster.objects(), Ctx::background());
    let id = started(&cluster, "multi").await;
    let abort = objects.abort_multipart_upload(&ctx, UploadRef::new("no-such-bucket", "multi", &id), ObjectOptions::default()).await;
    assert!(abort.is_err(), "{abort:?}");
    objects.abort_multipart_upload(&ctx, UploadRef::new(BUCKET, "multi", &id), ObjectOptions::default()).await.expect("abort");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_heal_of_the_format_waits_for_the_lock_of_the_format_file_and_gives_up() {
    let cluster = Cluster::start("pg3-format-lock", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let lock = pools.new_ns_lock(pools.sys().meta(), &["format.json"]);
    let held = lock.get_lock(&ctx, &pools.deps.operation_timeout).await.expect("the format file is free");
    assert!(pools.heal_format(&short(), true).await.is_err());
    lock.unlock_exclusive(held);
    pools.heal_format(&ctx, true).await.expect("a dry run of the heal of the format of healthy drives");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prefix_is_deleted_from_every_pool_and_the_objects_under_it_are_gone() {
    let cluster = Cluster::start("pg3-delete-prefix", 2).await;
    for (pool, name) in [(0, "dir/one"), (1, "dir/two"), (1, "other")] {
        cluster.put_in(pool, name, &payload(300), ObjectOptions::default()).await;
    }
    let options = ObjectOptions { delete_prefix: true, ..Default::default() };
    cluster.objects().delete_object(&Ctx::background(), BUCKET, "dir/", options).await.expect("the prefix is deleted");
    assert!(!cluster.has_entry(0, "dir/one") && !cluster.has_entry(1, "dir/two"));
    assert!(cluster.has_entry(1, "other"), "the object outside of the prefix stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_in_maintenance_counts_the_drives_of_other_nodes_that_heal_and_logs_them_for_a_vmware_deployment() {
    use s3lite_types::reloc::erasure::HealthOptions;
    let cluster = Cluster::start("pg3-health-vmware", 2).await;
    let tracker = std::path::Path::new(&cluster.drive_paths()[0]).join(".s3lite.sys").join("buckets").join(".healing.bin");
    std::fs::create_dir_all(tracker.parent().expect("directory")).expect("directory");
    std::fs::write(&tracker, [0xc1]).expect("a healing tracker");
    tokio::time::sleep(Duration::from_millis(1500)).await; // the info of a drive is cached for a second
    // no drive is local any more: every drive is one of another node
    cluster.pools().deps.drives.replace_map(std::collections::HashMap::new());

    let report = cluster.objects().health(&Ctx::background(), HealthOptions { maintenance: true, deployment_type: "VMWare".to_string(), no_logging: false }).await;
    assert_eq!(report.healing_drives, 1, "{report:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_copied_from_a_reader_that_others_hold_too_is_copied_from_a_reader_of_its_own() {
    let cluster = Cluster::start("pg3-part-copy-shared", 2).await;
    let (pools, objects, ctx) = (cluster.pools(), cluster.objects(), Ctx::background());
    cluster.put_in(0, "source", &payload(5000), ObjectOptions::default()).await;
    let id = started(&cluster, "target").await;
    let mut src_info = objects.get_object_info(&ctx, BUCKET, "source", ObjectOptions::default()).await.expect("the source");
    let shared = std::sync::Arc::new(reader_of(&payload(5000)));
    let also_held = shared.clone();
    src_info.put_obj_reader = Some(shared);
    let copy = CopySpec { src_bucket: BUCKET, src_object: "source", dst_bucket: BUCKET, dst_object: "target", src_info, src_opts: Default::default(), dst_opts: Default::default() };
    let copied = pools.copy_object_part(&ctx, CopyPartSpec { copy, upload_id: &id, part_id: 1, start_offset: 0, length: 5000 }).await;
    drop(also_held);
    assert!(copied.is_ok(), "{copied:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_of_an_object_with_copies_in_two_pools_stops_at_the_pool_that_cannot_read_or_cannot_delete_its_copy() {
    // the older copy is the first one to go; a pool that cannot remove it keeps the newer copy where it is
    let cluster = Cluster::start_unversioned("pg3-delete-two-copies", 2).await;
    cluster.put_null(0, "o", 200).await;
    cluster.put_null(1, "o", 100).await;
    cluster.break_pool(0, Op::DeleteVersion);
    cluster.break_pool(0, Op::RenameData);
    cluster.break_pool(0, Op::RenameFile);
    cluster.break_pool(0, Op::Delete);
    let refused = cluster.delete("o", ObjectOptions::default()).await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(cluster.holds(1, "o", "").await, "the newer copy is still served");
    cluster.faults.clear();

    // a pool that cannot read its copy is not trusted to have it deleted
    cluster.break_pool(0, Op::ReadXl);
    cluster.break_pool(0, Op::ReadVersion);
    let unreadable = cluster.delete("o", ObjectOptions::default()).await;
    assert!(unreadable.is_err(), "{unreadable:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conditional_delete_of_an_object_that_cannot_be_read_is_refused_and_the_object_stays() {
    let cluster = Cluster::start_unversioned("pg3-precondition-unreadable", 2).await;
    cluster.put_null(0, "p", 100).await;
    cluster.break_pool(0, Op::ReadXl);
    cluster.break_pool(0, Op::ReadVersion);
    let (check, seen) = precondition(false);
    let refused = cluster.delete("p", ObjectOptions { check_precond_fn: Some(check), ..Default::default() }).await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(seen.lock().is_empty(), "the condition is not judged on a state nobody could read");
    cluster.faults.clear();
    assert!(cluster.holds(0, "p", "").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_that_holds_the_lock_of_the_object_already_does_not_take_it_again() {
    let cluster = Cluster::start("pg3-read-no-lock", 2).await;
    cluster.put_in(0, "o", &payload(300), ObjectOptions::default()).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let lock = pools.new_ns_lock(BUCKET, &["o"]);
    let held = lock.get_lock(&ctx, &pools.deps.operation_timeout).await.expect("the object is free");
    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let read = cluster.objects().get_object_n_info(&short(), ObjectRef::new(BUCKET, "o"), request, ObjectOptions { no_lock: true, ..Default::default() }).await;
    assert!(read.is_ok(), "the caller holds the lock: the read does not wait for it");
    lock.unlock_exclusive(held);
}
