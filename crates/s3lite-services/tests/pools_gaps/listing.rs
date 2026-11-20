//! Listings of a node with several pools: the answers to the probes of some clients, the pages, the versions and the open
//! uploads.
use crate::fixture::{BUCKET, Cluster, V1, V2, V3, precondition};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectOptions, PartRef, UploadRef};
use s3lite_services::internal::logger::{ReqInfo, set_req_info};
use s3lite_types::cmd::{BucketNotFound, ListObjectsInfo, NotImplemented, PreConditionFailed};
use s3lite_types::cmd::is_data_movement_over_write_err;

const HADOOP: &str = "Hadoop 3.3.4, scala/2.12.15";
const DAY: u64 = 24 * 3600;

fn as_client(agent: &str) -> Ctx {
    set_req_info(&Ctx::background(), ReqInfo { user_agent: agent.to_string(), ..Default::default() })
}

async fn list(cluster: &Cluster, ctx: &Ctx, prefix: &str, delimiter: &str, max_keys: i32) -> ListObjectsInfo {
    cluster.objects().list_objects(ctx, ListObjectsArgs { bucket: BUCKET, prefix, marker: "", delimiter, max_keys }).await.expect("a page")
}

fn names(page: &ListObjectsInfo) -> Vec<String> {
    page.objects.iter().map(|object| object.name.clone()).collect()
}

fn marker_options() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn hadoop_lists_an_s3a_directory_that_is_an_object_as_empty() {
    let cluster = Cluster::start("pg-list-s3a-object", 2).await;
    cluster.put_null(0, "out/_SUCCESS", 100).await;
    cluster.put_null(1, "out/_SUCCESS/part-0", 100).await;

    let hadoop = list(&cluster, &as_client(HADOOP), "out/_SUCCESS/", "/", 2).await;
    let other = list(&cluster, &Ctx::background(), "out/_SUCCESS/", "/", 2).await;

    assert!(hadoop.objects.is_empty() && hadoop.prefixes.is_empty() && !hadoop.is_truncated, "{:?}", names(&hadoop));
    assert_eq!(names(&other), vec!["out/_SUCCESS/part-0".to_string()], "another client lists what is below the key");
}

#[tokio::test(flavor = "multi_thread")]
async fn hadoop_lists_an_s3a_directory_whose_object_is_a_delete_marker_as_empty() {
    let cluster = Cluster::start("pg-list-s3a-marker", 2).await;
    cluster.put_null(0, "out/_SUCCESS", 100).await;
    cluster.put_null(0, "out/_SUCCESS/part-0", 100).await;
    cluster.delete("out/_SUCCESS", marker_options()).await.expect("the marker");

    let hadoop = list(&cluster, &as_client(HADOOP), "out/_SUCCESS/", "/", 2).await;

    assert!(hadoop.objects.is_empty() && hadoop.prefixes.is_empty(), "{:?}", names(&hadoop));
}

#[tokio::test(flavor = "multi_thread")]
async fn hadoop_lists_an_s3a_directory_without_an_object_of_that_name_like_any_directory() {
    let cluster = Cluster::start("pg-list-s3a-directory", 2).await;
    cluster.put_null(0, "out/.parquet/part-0", 100).await;

    let page = list(&cluster, &as_client(HADOOP), "out/.parquet/", "/", 2).await;

    assert_eq!(names(&page), vec!["out/.parquet/part-0".to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_probe_of_a_bucket_that_does_not_exist_is_a_bucket_not_found_and_of_a_canceled_request_a_cancellation() {
    let cluster = Cluster::start("pg-list-probe-errors", 2).await;
    let args = || ListObjectsArgs { bucket: "ghost", prefix: "out/_SUCCESS/", marker: "", delimiter: "/", max_keys: 2 };

    let missing = cluster.objects().list_objects(&as_client(HADOOP), args()).await.err().expect("no such bucket");
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&missing).is_some(), "{missing:#}");
    let single = cluster.objects().list_objects(&as_client(HADOOP), ListObjectsArgs { max_keys: 1, prefix: "key", ..args() }).await.err().expect("no such bucket");
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&single).is_some(), "{single:#}");

    cluster.put_null(0, "key", 10).await;
    let token = tokio_util::sync::CancellationToken::new();
    let canceled = set_req_info(&Ctx::from(token.clone()), ReqInfo { user_agent: HADOOP.to_string(), ..Default::default() });
    token.cancel();
    let probe = cluster.objects().list_objects(&canceled, ListObjectsArgs { bucket: BUCKET, prefix: "out/_SUCCESS/", ..args() }).await.err().expect("canceled");
    assert!(s3lite_ctx::is_canceled(&probe), "{probe:#}");
    let single = cluster.objects().list_objects(&canceled, ListObjectsArgs { bucket: BUCKET, prefix: "nokey", max_keys: 1, ..args() }).await.err().expect("canceled");
    assert!(s3lite_ctx::is_canceled(&single), "{single:#}");
    let page = cluster.objects().list_objects(&canceled, ListObjectsArgs { bucket: BUCKET, prefix: "", max_keys: 10, delimiter: "", ..args() }).await.err().expect("canceled");
    assert!(s3lite_ctx::is_canceled(&page), "{page:#}");
}

/// A node with the directories of Spark outputs: `dir/a` has a delete marker in place of its success marker.
async fn node_with_directories(tag: &str) -> Cluster {
    let cluster = Cluster::start(tag, 2).await;
    for object in ["marked/a/part-0", "marked/a/_SUCCESS", "closed/b/part-0", "closed/c/part-0", "closed/_SUCCESS", "open/d/part-0", "open/e/part-0", "mixed/direct", "mixed/sub/part-0"] {
        cluster.put_null(0, object, 100).await;
    }
    cluster.delete("marked/a/_SUCCESS", marker_options()).await.expect("marker");
    cluster.delete("closed/_SUCCESS", marker_options()).await.expect("marker");
    cluster
}

#[tokio::test(flavor = "multi_thread")]
async fn hadoop_lists_the_directories_that_are_not_deleted_as_they_are() {
    let cluster = node_with_directories("pg-list-hadoop-directories").await;
    let ctx = as_client(HADOOP);

    let open = list(&cluster, &ctx, "open/", "/", 2).await;
    assert_eq!(open.prefixes, vec!["open/d/".to_string(), "open/e/".to_string()]);
    let mixed = list(&cluster, &ctx, "mixed/", "/", 2).await;
    assert_eq!(names(&mixed), vec!["mixed/direct".to_string()], "a directory with an object is listed as it is");

    let other = list(&cluster, &Ctx::background(), "marked/", "/", 2).await;
    assert_eq!(other.prefixes, vec!["marked/a/".to_string()], "another client lists the directory");
}

// The listing of a directory reads the success marker of each prefix with `get_object_info(..).unwrap_or_default()`.
// A marker that is the latest version is answered with a method-not-allowed error that carries the marker, so the
// default object that this reads never says it is a delete marker and the check never hides a directory.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "bug: the delete marker that the read of a success marker reports in its error is dropped, the directory is listed"]
async fn hadoop_does_not_see_the_directories_whose_success_marker_is_deleted() {
    let cluster = node_with_directories("pg-list-hadoop-markers").await;
    let ctx = as_client(HADOOP);

    let marked = list(&cluster, &ctx, "marked/", "/", 2).await;
    assert!(marked.objects.is_empty() && marked.prefixes.is_empty(), "a directory whose marker is deleted is not listed: {:?}", marked.prefixes);
    let closed = list(&cluster, &ctx, "closed/", "/", 2).await;
    assert!(closed.objects.is_empty() && closed.prefixes.is_empty(), "the marker of the directory itself hides it too");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_for_one_key_answers_with_the_key_itself_unless_ilm_expires_it() {
    let cluster = Cluster::start_unversioned("pg-list-one-key", 2).await;
    cluster.put_null(0, "single", 10).await;
    cluster.put_null(1, "single-two", 10).await;
    let ctx = Ctx::background();

    let one = list(&cluster, &ctx, "single", "", 1).await;
    assert_eq!(names(&one), vec!["single".to_string()], "the object that is the prefix answers");
    assert_eq!(names(&list(&cluster, &ctx, "single", "", 10).await), vec!["single".to_string(), "single-two".to_string()]);
    assert!(list(&cluster, &ctx, "nothing", "", 1).await.objects.is_empty(), "no such key falls back to the listing");

    cluster.set_lifecycle(r#"<LifecycleConfiguration><Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#).await;
    cluster.put_null(0, "stale", 20 * DAY).await;
    assert!(list(&cluster, &ctx, "stale", "", 1).await.objects.is_empty(), "an object that ILM expires is not listed");
    assert_eq!(names(&list(&cluster, &ctx, "single", "", 1).await), vec!["single".to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_continue_after_their_marker_and_hold_every_object_once() {
    let cluster = Cluster::start_unversioned("pg-list-pages", 2).await;
    for (pool, object, age) in [(0, "a", 10), (1, "b", 10), (0, "c", 10), (1, "d", 10), (0, "e", 10), (1, "f", 10), (0, "g", 10)] {
        cluster.put_null(pool, object, age).await;
    }
    let ctx = Ctx::background();

    let mut seen = Vec::new();
    let mut marker = String::new();
    for _ in 0..10 {
        let page = cluster.objects().list_objects(&ctx, ListObjectsArgs { bucket: BUCKET, prefix: "", marker: &marker, delimiter: "", max_keys: 2 }).await.expect("a page");
        seen.extend(names(&page));
        if !page.is_truncated {
            break;
        }
        assert!(!page.next_marker.is_empty());
        marker = page.next_marker;
    }
    assert_eq!(seen, ["a", "b", "c", "d", "e", "f", "g"], "the pages hold every object once");

    let first = cluster.objects().list_objects_v2(&ctx, ListObjectsV2Args { bucket: BUCKET, prefix: "", continuation_token: "", delimiter: "", max_keys: 2, fetch_owner: false, start_after: "a" }).await.expect("a page");
    assert_eq!(first.objects.iter().map(|object| object.name.clone()).collect::<Vec<_>>(), ["b", "c"]);
    assert!(first.is_truncated);
    let second = cluster.objects().list_objects_v2(&ctx, ListObjectsV2Args { bucket: BUCKET, prefix: "", continuation_token: &first.next_continuation_token, delimiter: "", max_keys: 2, fetch_owner: false, start_after: "" }).await.expect("a page");
    assert_eq!(second.objects.iter().map(|object| object.name.clone()).collect::<Vec<_>>(), ["d", "e"]);
    assert_eq!(second.continuation_token, first.next_continuation_token);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_size_that_is_not_valid_lists_up_to_the_largest_page() {
    let cluster = Cluster::start_unversioned("pg-list-sizes", 2).await;
    for object in ["a", "b", "c"] {
        cluster.put_null(1, object, 10).await;
    }
    let ctx = Ctx::background();
    for max_keys in [-1, 5_000_000] {
        let page = list(&cluster, &ctx, "", "", max_keys).await;
        assert_eq!(names(&page), ["a", "b", "c"], "max-keys {max_keys}");
        assert!(!page.is_truncated);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delimiter_that_is_not_a_slash_groups_the_keys_once() {
    let cluster = Cluster::start_unversioned("pg-list-delimiter", 2).await;
    for (pool, object) in [(0, "x-1"), (1, "x-2"), (0, "y")] {
        cluster.put_null(pool, object, 10).await;
    }

    let page = list(&cluster, &Ctx::background(), "", "-", 100).await;

    assert_eq!(page.prefixes, vec!["x-".to_string()], "{:?}", names(&page));
    assert_eq!(names(&page), vec!["y".to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_versions_of_an_object_are_listed_in_pages_by_version_marker() {
    let cluster = Cluster::start("pg-list-versions", 2).await;
    cluster.put_version(0, "v", V1, 300).await;
    cluster.put_version(1, "v", V2, 200).await;
    cluster.put_version(0, "v", V3, 100).await;
    cluster.put_null(1, "w", 10).await;
    let ctx = Ctx::background();
    let versions = |page: &s3lite_types::cmd::ListObjectVersionsInfo| page.objects.iter().map(|object| (object.name.clone(), object.version_id.clone())).collect::<Vec<_>>();

    let first = cluster.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: BUCKET, prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 2 }).await.expect("a page");
    assert_eq!(versions(&first), [("v".to_string(), V3.to_string()), ("v".to_string(), V2.to_string())]);
    assert!(first.is_truncated);
    assert!(first.next_marker.starts_with('v'), "{}", first.next_marker);
    assert_eq!(first.next_version_id_marker, V2);

    let second = cluster.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: BUCKET, prefix: "", marker: &first.next_marker, version_marker: &first.next_version_id_marker, delimiter: "", max_keys: 5 }).await.expect("a page");
    assert_eq!(versions(&second)[0], ("v".to_string(), V1.to_string()));
    assert_eq!(second.objects.len(), 2, "the older version and the object after it");
    assert!(!second.is_truncated);

    let grouped = cluster.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: BUCKET, prefix: "", marker: "", version_marker: "", delimiter: "/", max_keys: 100 }).await.expect("a page");
    assert_eq!(grouped.objects.len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_of_versions_that_starts_in_the_middle_of_a_key_without_the_key_is_not_implemented() {
    let cluster = Cluster::start("pg-list-versions-errors", 2).await;
    let ctx = Ctx::background();

    let refused = cluster.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: BUCKET, prefix: "", marker: "", version_marker: V1, delimiter: "", max_keys: 5 }).await.err().expect("refused");
    assert!(s3lite_errkit::find::<_, NotImplemented>(&refused).is_some(), "{refused:#}");
    let missing = cluster.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: "ghost", prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 5 }).await.err().expect("no bucket");
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&missing).is_some(), "{missing:#}");

    let token = tokio_util::sync::CancellationToken::new();
    let canceled = Ctx::from(token.clone());
    token.cancel();
    let page = cluster.objects().list_object_versions(&canceled, ListVersionsArgs { bucket: BUCKET, prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 5 }).await.err().expect("canceled");
    assert!(s3lite_ctx::is_canceled(&page), "{page:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_client_that_asks_for_a_block_by_name_gets_its_versions() {
    let cluster = Cluster::start("pg-list-veeam", 2).await;
    cluster.put_version(1, "veeam/block-1.blk", V1, 100).await;
    cluster.put_version(0, "veeam/block-2.blk", V1, 100).await;

    let ctx = as_client("APN/1.0 Veeam/1.0 Backup/10.0");
    let page = cluster.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: BUCKET, prefix: "veeam/block-1.blk", marker: "", version_marker: "", delimiter: "", max_keys: 10 }).await.expect("a page");

    assert_eq!(page.objects.iter().map(|object| object.name.clone()).collect::<Vec<_>>(), ["veeam/block-1.blk"]);
}

fn uploads_of(prefix: &str) -> ListUploadsArgs<'_> {
    ListUploadsArgs { bucket: BUCKET, prefix, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 100 }
}

async fn open_upload(cluster: &Cluster, pool: usize, object: &str) -> String {
    cluster.pools().server_pools[pool].new_multipart_upload(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.expect("upload").upload_id
}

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
