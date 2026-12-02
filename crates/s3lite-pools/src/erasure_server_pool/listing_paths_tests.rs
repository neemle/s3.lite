//! The listing of a bucket over drives that are all in memory: the page of names, the marker that continues
//! it, the prefixes a delimiter groups, and the requests that answer without walking the drives at all.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;

async fn write(pools: &ErasureServerPools, object: &str, bytes: &[u8]) {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), &mut body, ObjectOptions::default()).await.unwrap();
}

async fn list(pools: &ErasureServerPools, bucket: &str, prefix: &str, marker: &str, delimiter: &str, max_keys: i32) -> ListObjectsInfo {
    let ctx = Ctx::background();
    let api: &ErasureServerPools = pools;
    api.list_objects(&ctx, ListObjectsArgs { bucket, prefix, marker, delimiter, max_keys }).await.unwrap()
}

fn names(page: &ListObjectsInfo) -> Vec<String> {
    page.objects.iter().map(|object| object.name.clone()).collect()
}

fn v2_names(page: &ListObjectsV2Info) -> Vec<String> {
    page.objects.iter().map(|object| object.name.clone()).collect()
}

async fn three_objects(pools: &ErasureServerPools) {
    for object in ["note.txt", "archive/image.jpg", "archive/report.pdf"] {
        write(pools, object, b"body").await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_answers_the_objects_it_holds_ordered_by_name() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let page = list(&pools, WRITABLE_BUCKET, "", "", "", 1000).await;
    assert_eq!(names(&page), ["archive/image.jpg", "archive/report.pdf", "note.txt"]);
    assert!(page.prefixes.is_empty(), "a listing without a delimiter names no prefix");
    assert!(!page.is_truncated);
    assert_eq!(page.next_marker, "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_of_a_listing_continues_with_the_marker_it_answers() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let first = list(&pools, WRITABLE_BUCKET, "", "", "", 2).await;
    assert_eq!(names(&first), ["archive/image.jpg", "archive/report.pdf"]);
    assert!(first.is_truncated, "a third object waits beyond the page");
    assert!(!first.next_marker.is_empty());

    let second = list(&pools, WRITABLE_BUCKET, "", &first.next_marker, "", 2).await;
    assert_eq!(names(&second), ["note.txt"]);
    assert!(!second.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slash_delimiter_groups_the_names_under_a_directory() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let page = list(&pools, WRITABLE_BUCKET, "", "", "/", 1000).await;
    assert_eq!(names(&page), ["note.txt"]);
    assert_eq!(page.prefixes, ["archive/"]);
    assert!(!page.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_prefix_keeps_only_the_names_that_start_with_it() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let page = list(&pools, WRITABLE_BUCKET, "archive/", "", "", 1000).await;
    assert_eq!(names(&page), ["archive/image.jpg", "archive/report.pdf"]);

    let deep = list(&pools, WRITABLE_BUCKET, "archive/image", "", "", 1000).await;
    assert_eq!(names(&deep), ["archive/image.jpg"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_with_no_room_in_the_page_answers_nothing() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let page = list(&pools, WRITABLE_BUCKET, "", "", "", 0).await;
    assert!(page.objects.is_empty());
    assert!(page.prefixes.is_empty());
    assert!(!page.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_outside_the_prefix_answers_an_empty_page() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let page = list(&pools, WRITABLE_BUCKET, "archive/", "note.txt", "", 10).await;
    assert!(page.objects.is_empty());
    assert!(!page.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_before_the_prefix_lists_from_the_prefix() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let page = list(&pools, WRITABLE_BUCKET, "archive/", "a", "", 10).await;
    assert_eq!(names(&page), ["archive/image.jpg", "archive/report.pdf"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_was_never_made_refuses_a_listing() {
    let (pools, _) = writable_pools(1, 4);

    let ctx = Ctx::background();
    let page = (&*pools).list_objects(&ctx, ListObjectsArgs { bucket: "missing", prefix: "", marker: "", delimiter: "", max_keys: 0 }).await;
    let error = page.err().expect("a bucket that was never made is refused");
    assert!(is_err_bucket_not_found(&error), "{error:#}");
}

// --- the versions a name keeps ------------------------------------------

async fn write_versioned(pools: &ErasureServerPools, bytes: &[u8]) -> ObjectInfo {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    let options = ObjectOptions { versioned: true, ..Default::default() };
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

async fn list_versions(pools: &ErasureServerPools, prefix: &str, marker: &str, version_marker: &str, max_keys: i32) -> ListObjectVersionsInfo {
    let ctx = Ctx::background();
    let api: &ErasureServerPools = pools;
    let args = ListVersionsArgs { bucket: WRITABLE_BUCKET, prefix, marker, version_marker, delimiter: "", max_keys };
    api.list_object_versions(&ctx, args).await.unwrap()
}

fn versions(page: &ListObjectVersionsInfo) -> Vec<String> {
    page.objects.iter().map(|version| version.version_id.clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versioned_name_answers_every_version_the_bucket_kept() {
    let (pools, _) = writable_pools(1, 4);
    let first = write_versioned(&pools, b"the first body").await;
    let second = write_versioned(&pools, b"the second body, which is longer").await;

    let page = list_versions(&pools, "", "", "", 100).await;
    assert_eq!(versions(&page).len(), 2, "both versions of the name are listed");
    assert!(versions(&page).contains(&first.version_id));
    assert!(versions(&page).contains(&second.version_id));
    assert!(page.objects.iter().any(|version| version.version_id == second.version_id && version.is_latest));
    assert!(!page.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_of_the_version_listing_continues_with_both_markers_it_answers() {
    let (pools, _) = writable_pools(1, 4);
    let first = write_versioned(&pools, b"the first body").await;
    let second = write_versioned(&pools, b"the second body, which is longer").await;

    let page = list_versions(&pools, "", "", "", 1).await;
    assert_eq!(versions(&page).len(), 1, "one version fits in the page");
    assert!(page.is_truncated);
    assert!(!page.next_marker.is_empty());
    assert!(!page.next_version_id_marker.is_empty());

    let next = list_versions(&pools, "", &page.next_marker, &page.next_version_id_marker, 1).await;
    assert_eq!(versions(&next).len(), 1);
    let mut listed = versions(&page);
    listed.extend(versions(&next));
    listed.sort();
    let mut expected = vec![first.version_id.clone(), second.version_id.clone()];
    expected.sort();
    assert_eq!(listed, expected, "the two pages hold the two versions once");
    assert!(!next.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_listing_refuses_a_version_marker_without_a_name_marker() {
    let (pools, _) = writable_pools(1, 4);
    write_versioned(&pools, b"the first body").await;

    let ctx = Ctx::background();
    let args = ListVersionsArgs { bucket: WRITABLE_BUCKET, prefix: "", marker: "", version_marker: "a-version", delimiter: "", max_keys: 10 };
    let refused = (&*pools).list_object_versions(&ctx, args).await;
    let error = refused.err().expect("a version marker alone is not implemented");
    assert!(s3lite_errkit::find::<_, NotImplemented>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plain_listing_of_a_name_with_two_versions_answers_the_newest_only() {
    let (pools, _) = writable_pools(1, 4);
    write_versioned(&pools, b"the first body").await;
    let second = write_versioned(&pools, b"the second body, which is longer").await;

    let page = list(&pools, WRITABLE_BUCKET, "", "", "", 100).await;
    assert_eq!(names(&page), [WRITABLE_OBJECT]);
    assert_eq!(page.objects[0].version_id, second.version_id, "the name stands for its newest version");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_versioned_name_leaves_a_marker_a_plain_listing_hides() {
    let (pools, _) = writable_pools(1, 4);
    write_versioned(&pools, b"the body a versioned bucket keeps").await;
    let ctx = Ctx::background();
    (&*pools).delete_object(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();

    let kept = list_versions(&pools, "", "", "", 100).await;
    assert_eq!(kept.objects.len(), 2, "the version that was written and the marker the delete left");
    assert_eq!(kept.objects.iter().filter(|version| version.delete_marker).count(), 1, "the newest version of the name is the marker");

    let page = list(&pools, WRITABLE_BUCKET, "", "", "", 100).await;
    assert!(page.objects.is_empty(), "a name under a delete marker is not listed");
}

// --- the second listing version -----------------------------------------

async fn list_v2(pools: &ErasureServerPools, prefix: &str, token: &str, start_after: &str, max_keys: i32) -> ListObjectsV2Info {
    let ctx = Ctx::background();
    let api: &ErasureServerPools = pools;
    let args = ListObjectsV2Args { bucket: WRITABLE_BUCKET, prefix, continuation_token: token, delimiter: "", max_keys, fetch_owner: false, start_after };
    api.list_objects_v2(&ctx, args).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_v2_listing_continues_after_the_name_the_caller_names() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let page = list_v2(&pools, "", "", "archive/report.pdf", 10).await;
    assert_eq!(v2_names(&page), ["note.txt"]);
    assert!(!page.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_v2_listing_continues_with_the_token_it_answered() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let first = list_v2(&pools, "", "", "", 2).await;
    assert_eq!(v2_names(&first), ["archive/image.jpg", "archive/report.pdf"]);
    assert!(first.is_truncated);
    assert!(!first.next_continuation_token.is_empty());

    let second = list_v2(&pools, "", &first.next_continuation_token, "", 2).await;
    assert_eq!(v2_names(&second), ["note.txt"]);
    assert!(!second.is_truncated);
}

// --- the probes some clients send instead of a listing -------------------

fn hadoop_request() -> Ctx {
    let request = crate::internal::logger::ReqInfo {
        user_agent: "Apache-HttpClient/4.5.13 (Hadoop 3.3.4, scala/2.12.15)".to_string(),
        api: "GetObjectListV2".to_string(),
        ..Default::default()
    };
    crate::internal::logger::set_req_info(&Ctx::background(), request)
}

async fn hadoop_list(pools: &ErasureServerPools, prefix: &str) -> ListObjectsInfo {
    let ctx = hadoop_request();
    let api: &ErasureServerPools = pools;
    api.list_objects(&ctx, ListObjectsArgs { bucket: WRITABLE_BUCKET, prefix, marker: "", delimiter: "/", max_keys: 2 }).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hadoop_request_for_a_directory_object_answers_an_empty_page() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "parquet/_SUCCESS", b"the marker of a finished directory").await;
    write(&pools, "parquet/part-0001.parquet", b"rows").await;

    let page = hadoop_list(&pools, "parquet/_SUCCESS/").await;
    assert!(page.objects.is_empty() && page.prefixes.is_empty(), "the object behind the directory is answered without walking it");
    assert!(!page.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hadoop_listing_of_a_directory_answers_what_is_directly_under_it() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "parquet/part-0001.parquet", b"rows").await;
    write(&pools, "parquet/nested/part-0002.parquet", b"more rows").await;

    let page = hadoop_list(&pools, "parquet/").await;
    assert_eq!(names(&page), ["parquet/part-0001.parquet"], "the file directly under the directory answers it");
    assert_eq!(page.prefixes, ["parquet/nested/"], "and so does the directory under it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hadoop_listing_of_a_directory_of_directories_answers_the_directories() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools, "data/nested/part.txt", b"rows").await;

    let page = hadoop_list(&pools, "data/").await;
    assert!(page.objects.is_empty());
    assert_eq!(page.prefixes, ["data/nested/"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_that_names_one_object_answers_it_without_listing() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let page = list(&pools, WRITABLE_BUCKET, "archive/report.pdf", "", "", 1).await;
    assert_eq!(names(&page), ["archive/report.pdf"]);
    assert!(!page.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_for_one_object_that_is_not_there_lists_the_bucket_instead() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let page = list(&pools, WRITABLE_BUCKET, "archive/absent.pdf", "", "", 1).await;
    assert!(page.objects.is_empty(), "no name starts with the one the caller named");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_probe_of_one_object_of_a_bucket_that_holds_nothing_answers_no_names() {
    let (pools, _) = writable_pools(1, 4);

    // The read of the name answers that it is absent, so the probe of one named object
    // hands the listing to the drives, and the drives of a bucket holding nothing answer
    // no name. NoSuchBucket is the answer of the S3 layer: the pools never build it.
    let ctx = Ctx::background();
    let args = ListObjectsArgs { bucket: "missing", prefix: "note.txt", marker: "", delimiter: "", max_keys: 1 };
    let page = (&*pools).list_objects(&ctx, args).await.expect("the listing of a bucket that holds nothing is answered");
    assert!(page.objects.is_empty() && page.prefixes.is_empty());
}
