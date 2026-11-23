use crate::fixture::{BUCKET, Cluster, V1, V2, V3, precondition};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{
    ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectOptions, PartRef,
    UploadRef,
};
use s3lite_services::internal::logger::{ReqInfo, set_req_info};
use s3lite_types::cmd::{
    BucketNotFound, ListObjectsInfo, NotImplemented, PreConditionFailed,
    is_data_movement_over_write_err,
};
use crate::listing::constants::HADOOP;
use crate::listing::an_that::{as_client, list, names, open_upload, uploads_of};

async fn upload_names(cluster: &Cluster, prefix: &str) -> Vec<String> {
    let page = cluster.objects().list_multipart_uploads(&Ctx::background(), uploads_of(prefix)).await.expect("uploads");
    let mut names: Vec<String> = page.uploads.iter().map(|upload| upload.object.clone()).collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn the_open_uploads_of_every_pool_are_listed_by_prefix() {
    let cluster = Cluster::start_unversioned("pg-list-uploads", 2).await;
    open_upload(&cluster, 0, "m/one").await;
    open_upload(&cluster, 1, "m/two").await;
    open_upload(&cluster, 1, "other").await;

    assert_eq!(upload_names(&cluster, "m/").await, ["m/one", "m/two"]);
    assert_eq!(upload_names(&cluster, "").await, ["m/one", "m/two", "other"]);
    let missing = cluster.objects().list_multipart_uploads(&Ctx::background(), ListUploadsArgs { bucket: "ghost", ..uploads_of("") }).await.expect_err("no bucket");
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&missing).is_some(), "{missing:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_upload_of_a_key_goes_to_the_pool_that_already_has_an_upload_of_it() {
    let cluster = Cluster::start_unversioned("pg-upload-same-pool", 2).await;
    open_upload(&cluster, 1, "key").await;

    let second = cluster.objects().new_multipart_upload(&Ctx::background(), BUCKET, "key", ObjectOptions::default()).await.expect("upload").upload_id;

    // the part goes to the pool that holds the upload: completing it there leaves the object in that pool
    let part = cluster.objects().put_object_part(&Ctx::background(), PartRef { upload: UploadRef::new(BUCKET, "key", &second), part_id: 1 }, s3lite_testkit::services_server::reader_of(b"data"), ObjectOptions::default()).await.expect("part");
    let parts = vec![s3lite_types::cmd::CompletePart { part_number: part.part_number, e_tag: part.e_tag, ..Default::default() }];
    cluster.objects().complete_multipart_upload(&Ctx::background(), UploadRef::new(BUCKET, "key", &second), parts, ObjectOptions::default()).await.expect("completed");
    assert!(cluster.has_entry(1, "key") && !cluster.has_entry(0, "key"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_upload_avoids_a_pool_that_is_being_rebalanced() {
    let cluster = Cluster::start_unversioned("pg-upload-rebalancing", 2).await;
    crate::rebalance::arm_pool(&cluster, 0).await;
    let ctx = Ctx::background();

    for object in ["k1", "k2", "k3", "k4", "k5", "k6"] {
        let upload = cluster.objects().new_multipart_upload(&ctx, BUCKET, object, ObjectOptions::default()).await.expect("upload").upload_id;
        let part = cluster.objects().put_object_part(&ctx, PartRef { upload: UploadRef::new(BUCKET, object, &upload), part_id: 1 }, s3lite_testkit::services_server::reader_of(b"data"), ObjectOptions::default()).await.expect("part");
        let parts = vec![s3lite_types::cmd::CompletePart { part_number: part.part_number, e_tag: part.e_tag, ..Default::default() }];
        cluster.objects().complete_multipart_upload(&ctx, UploadRef::new(BUCKET, object, &upload), parts, ObjectOptions::default()).await.expect("completed");
        assert!(cluster.has_entry(1, object) && !cluster.has_entry(0, object), "{object} avoids the pool that is rebalanced");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_with_a_condition_starts_only_when_the_condition_holds() {
    let cluster = Cluster::start_unversioned("pg-upload-condition", 2).await;
    let ctx = Ctx::background();
    cluster.put_null(0, "existing", 10).await;

    let (holds, seen) = precondition(false);
    let started = cluster.objects().new_multipart_upload(&ctx, BUCKET, "existing", ObjectOptions { check_precond_fn: Some(holds), ..Default::default() }).await;
    assert!(started.is_ok(), "{started:?}");
    assert_eq!(seen.lock().len(), 1, "the condition is evaluated once, against the current object");

    let (fails, seen) = precondition(true);
    let refused = cluster.objects().new_multipart_upload(&ctx, BUCKET, "existing", ObjectOptions { check_precond_fn: Some(fails), ..Default::default() }).await.expect_err("the condition fails");
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&refused).is_some(), "{refused:#}");
    assert_eq!(seen.lock().len(), 1);

    let (holds, _) = precondition(false);
    let unlocked = cluster.objects().new_multipart_upload(&ctx, BUCKET, "fresh", ObjectOptions { check_precond_fn: Some(holds), no_lock: true, ..Default::default() }).await;
    assert!(unlocked.is_ok(), "{unlocked:?}");
    assert_eq!(upload_names(&cluster, "").await, ["existing", "fresh"], "only the uploads whose condition held exist");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_that_moves_data_is_refused_a_destination_that_is_its_own_source() {
    let cluster = Cluster::start_unversioned("pg-upload-same-pool-refused", 2).await;
    crate::rebalance::arm_pool(&cluster, 1).await;

    let refused = cluster.objects().new_multipart_upload(&Ctx::background(), BUCKET, "moved", ObjectOptions { data_movement: true, src_pool_idx: 0, ..Default::default() }).await.expect_err("the only pool that takes writes is the source");

    assert!(is_data_movement_over_write_err(&refused), "{refused:#}");
    assert!(upload_names(&cluster, "").await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn hadoop_lists_a_prefix_that_is_not_a_directory_like_any_other_client() {
    let cluster = Cluster::start("pg-list-hadoop-plain", 2).await;
    cluster.put_null(0, "dir/x", 100).await;

    let page = list(&cluster, &as_client(HADOOP), "dir", "/", 2).await;

    assert_eq!(page.prefixes, vec!["dir/".to_string()]);
}
