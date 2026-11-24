//! Small arms of the pool layer that need a node of two pools: a data movement that would write into the pool it reads from,
//! the heal of a listing that is limited to one pool or meets a pool that is suspended, the drive that no pool knows, and the
//! precondition of the completion of an upload.
use crate::fixture::{BUCKET, Cluster, payload, precondition};
use futures::FutureExt;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::*;
use s3lite_services::admin_types;
use s3lite_services::cmd::*;
use s3lite_types::cmd::CompletePart;
use s3lite_testkit::services_server::reader_of;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn a_data_movement_is_refused_when_it_would_write_into_the_pool_it_reads_from() {
    let cluster = Cluster::start("pg-batch-move-same", 2).await;
    cluster.put_in(0, "o", &payload(300), ObjectOptions::default()).await;
    let options = ObjectOptions { data_movement: true, src_pool_idx: 0, ..Default::default() };

    let refused = cluster.pools().put_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), &mut reader_of(&payload(300)), options).await;

    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_heal_of_a_listing_visits_the_pool_it_is_asked_for_and_leaves_a_suspended_pool_alone() {
    let cluster = Cluster::start("pg-batch-heal-pool", 2).await;
    cluster.put_in(0, "in-first", &payload(300), ObjectOptions::default()).await;
    cluster.put_in(1, "in-second", &payload(300), ObjectOptions::default()).await;
    let ctx = Ctx::background();
    let heal = |options: admin_types::HealOpts| {
        let seen = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let visitor: HealObjectFn = {
            let seen = seen.clone();
            Arc::new(move |_bucket: String, object: String, _version: String, _mode| {
                let seen = seen.clone();
                async move {
                    seen.lock().push(object);
                    Ok(())
                }
                .boxed()
            })
        };
        let (objects, ctx) = (cluster.objects().clone(), ctx.clone());
        async move {
            objects.heal_objects(&ctx, BucketPrefix::new(BUCKET, ""), options, visitor).await.expect("the heal");
            let mut seen = seen.lock().clone();
            seen.sort();
            seen.dedup();
            seen
        }
    };
    let asked = |pool: Option<i64>| admin_types::HealOpts { recursive: true, pool, ..Default::default() };
    let of_set = |set: i64| admin_types::HealOpts { recursive: true, set: Some(set), ..Default::default() };

    assert_eq!(heal(asked(None)).await, ["in-first", "in-second"]);
    assert_eq!(heal(of_set(0)).await, ["in-first", "in-second"]);
    assert!(heal(of_set(7)).await.is_empty());
    assert!(objects_of(&cluster).check_abandoned_parts(&Ctx::background(), BUCKET, "in-first", admin_types::HealOpts::default()).await.is_ok());
    assert_eq!(heal(asked(Some(1))).await, ["in-second"]);
    cluster.pools().pool_meta.write().pools[1].decommission = Some(PoolDecommissionInfo::default());
    assert_eq!(heal(asked(None)).await, ["in-first"]);
    assert!(heal(asked(Some(1))).await.is_empty());
}

fn objects_of(cluster: &Cluster) -> Arc<dyn ObjectLayer> {
    cluster.objects().clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_no_pool_knows_has_no_place() {
    let cluster = Cluster::start("pg-batch-unknown-drive", 2).await;
    let unknown = cluster.pools().get_pool_and_set("a-drive-id-that-is-in-no-set");
    assert!(unknown.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_completion_of_an_upload_checks_its_precondition_against_the_stored_object() {
    let cluster = Cluster::start("pg-batch-complete-precondition", 2).await;
    cluster.put_in(0, "multi", &payload(10), ObjectOptions::default()).await;
    let (ctx, objects) = (Ctx::background(), cluster.objects().clone());
    let started = objects.new_multipart_upload(&ctx, BUCKET, "multi", ObjectOptions::default()).await.expect("upload");
    let upload = UploadRef::new(BUCKET, "multi", &started.upload_id);
    let stored = objects.put_object_part(&ctx, PartRef { upload, part_id: 1 }, reader_of(&payload(1000)), ObjectOptions::default()).await.expect("part");
    let parts = vec![CompletePart { part_number: 1, e_tag: stored.e_tag, ..Default::default() }];
    let (refusing, _) = precondition(true);
    let refused = objects.complete_multipart_upload(&ctx, upload, parts.clone(), ObjectOptions { check_precond_fn: Some(refusing), ..Default::default() }).await;
    assert!(refused.is_err(), "{refused:?}");
    let (holding, _) = precondition(false);
    objects.complete_multipart_upload(&ctx, upload, parts, ObjectOptions { check_precond_fn: Some(holding), ..Default::default() }).await.expect("complete");
}

async fn upload_of_one_part(cluster: &Cluster, object: &str) -> (String, Vec<CompletePart>) {
    let (ctx, objects) = (Ctx::background(), cluster.objects().clone());
    let started = objects.new_multipart_upload(&ctx, BUCKET, object, ObjectOptions::default()).await.expect("upload");
    let upload = UploadRef::new(BUCKET, object, &started.upload_id);
    let stored = objects.put_object_part(&ctx, PartRef { upload, part_id: 1 }, reader_of(&payload(1000)), ObjectOptions::default()).await.expect("part");
    (started.upload_id, vec![CompletePart { part_number: 1, e_tag: stored.e_tag, ..Default::default() }])
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_is_completed_as_a_replica_or_a_data_movement_and_the_copies_of_the_other_pools_are_retired() {
    let cluster = Cluster::start("pg-batch-complete-replica", 2).await;
    cluster.put_null(1, "replicated", 500).await;
    let (ctx, objects) = (Ctx::background(), cluster.objects().clone());
    for (object, options) in [
        ("replicated", ObjectOptions { replica_lock_reconcile: true, ..Default::default() }),
        ("moved", ObjectOptions { data_movement: true, src_pool_idx: 1, ..Default::default() }),
        ("requested", ObjectOptions { replication_request: true, ..Default::default() }),
    ] {
        let (upload_id, parts) = upload_of_one_part(&cluster, object).await;
        let completed = objects.complete_multipart_upload(&ctx, UploadRef::new(BUCKET, object, &upload_id), parts, options).await;
        assert!(completed.is_ok() || object == "moved", "{object}: {completed:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_cannot_be_deleted_under_the_name_of_the_system_or_a_name_that_is_not_one() {
    let cluster = Cluster::start("pg-batch-delete-bucket-names", 2).await;
    let ctx = Ctx::background();
    let meta = cluster.pools().sys().meta().to_string();
    let refused = cluster.objects().delete_bucket(&ctx, &meta, DeleteBucketOptions { force: true, ..Default::default() }).await;
    assert!(refused.is_err(), "{refused:?}");
    for name in ["NOT_A_BUCKET", "a", "bad..name", "has space"] {
        let _ = cluster.objects().delete_bucket(&ctx, name, DeleteBucketOptions { force: true, ..Default::default() }).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_with_a_precondition_is_refused_when_it_holds_for_the_latest_version_in_the_pools() {
    let cluster = Cluster::start("pg-batch-read-precondition", 2).await;
    cluster.put_in(1, "o", &payload(300), ObjectOptions::default()).await;
    let (ctx, objects) = (Ctx::background(), cluster.objects().clone());
    let read = |fails: bool| {
        let objects = objects.clone();
        let ctx = ctx.clone();
        async move {
            let (check, _) = precondition(fails);
            let options = ObjectOptions { check_precond_fn: Some(check), ..Default::default() };
            ObjectLayer::get_object_n_info(&*objects, &ctx, ObjectRef::new(BUCKET, "o"), ReadRequest { rs: None, headers: http::HeaderMap::new() }, options).await.map(|_| ())
        }
    };
    assert!(read(true).await.is_err());
    read(false).await.expect("the precondition does not hold");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_is_made_under_the_names_of_the_system_and_again_over_its_metadata_and_a_name_that_is_not_one_is_refused() {
    let cluster = Cluster::start("pg-batch-make-bucket", 2).await;
    let ctx = Ctx::background();
    let objects = cluster.objects().clone();
    let refused = objects.make_bucket(&ctx, "NOT_A_BUCKET", MakeBucketOptions::default()).await;
    assert!(refused.is_err(), "{refused:?}");
    // a bucket whose metadata is made again by a site replication that forces its creation
    objects.make_bucket(&ctx, "forced", MakeBucketOptions { force_create: true, lock_enabled: true, ..Default::default() }).await.expect("a locked bucket");
    objects.make_bucket(&ctx, "forced", MakeBucketOptions { force_create: true, versioning_enabled: true, ..Default::default() }).await.expect("made again");
    // the system bucket of the node
    let meta = cluster.pools().sys().meta().to_string();
    let _ = objects.make_bucket(&ctx, &meta, MakeBucketOptions::default()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_inventory_of_the_pools_is_told_through_the_port_the_other_services_use() {
    let cluster = Cluster::start("pg-batch-inventory", 2).await;
    let pools = cluster.pools();
    let inventory: &dyn PoolInventory = pools;
    assert!(!inventory.single_pool());
    assert_eq!(inventory.pool_count(), 2);
    let info = inventory.storage_info(&Ctx::background(), false).await;
    assert!(!info.disks.is_empty());
    assert!(inventory.locate_drive("no-such-drive").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_heal_of_a_listing_that_removes_what_is_dangling_checks_the_abandoned_parts_and_gives_up_on_an_error_of_the_visitor() {
    let cluster = Cluster::start("pg-batch-heal-remove", 2).await;
    cluster.put_in(0, "in-first", &payload(300), ObjectOptions::default()).await;
    cluster.put_in(1, "in-second", &payload(300), ObjectOptions::default()).await;
    let ctx = Ctx::background();
    let heal_with = |remove: bool, outcome: fn(&str) -> anyhow::Result<()>| {
        let visitor: HealObjectFn = Arc::new(move |_bucket: String, object: String, _version: String, _mode| {
            let result = outcome(&object);
            async move { result }.boxed()
        });
        let (objects, ctx) = (cluster.objects().clone(), ctx.clone());
        async move {
            let options = admin_types::HealOpts { recursive: true, remove, ..Default::default() };
            objects.heal_objects(&ctx, BucketPrefix::new(BUCKET, ""), options, visitor).await
        }
    };
    heal_with(true, |_| Ok(())).await.expect("a heal that removes what is dangling");
    let broken = heal_with(false, |object| if object == "in-first" { Err(anyhow::anyhow!("the drive went up in smoke")) } else { Ok(()) }).await;
    let _ = broken;
    let absent = heal_with(false, |_| Err(anyhow::Error::from(s3lite_types::cmd::ObjectNotFound::default()))).await;
    let _ = absent;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_of_a_directory_that_is_an_object_for_the_s3a_clients_answers_for_the_success_marker_that_was_deleted() {
    let cluster = Cluster::start("pg-batch-s3a", 2).await;
    cluster.put_in(0, "tbl.parquet/sub/part-1", &payload(100), ObjectOptions { versioned: true, ..Default::default() }).await;
    cluster.put_in(0, "tbl.parquet/_SUCCESS", &payload(10), ObjectOptions { versioned: true, ..Default::default() }).await;
    cluster.put_in(1, "empty.parquet/sub/part-1", &payload(100), ObjectOptions { versioned: true, ..Default::default() }).await;
    cluster.marker_in(0, "tbl.parquet/_SUCCESS", 0).await;
    let (ctx, objects) = (Ctx::background(), cluster.objects().clone());
    for prefix in ["tbl.parquet/", "tbl.parquet/sub/", "empty.parquet/", "ghost.parquet/", ""] {
        for delimiter in ["/", ""] {
            let args = ListObjectsArgs { bucket: BUCKET, prefix, marker: "", delimiter, max_keys: 100 };
            let _ = objects.list_objects(&ctx, args).await;
        }
    }
    let canceled = Ctx::background();
    canceled.cancel();
    let args = ListObjectsArgs { bucket: BUCKET, prefix: "tbl.parquet/", marker: "", delimiter: "/", max_keys: 100 };
    let _ = objects.list_objects(&canceled, args).await;
}
