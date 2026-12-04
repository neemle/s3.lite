//! The requests a listing answers without walking the drives, and what ILM does to the names a listing meets: a
//! directory that a Hadoop client marks with a delete marker, a name the bucket rule has already expired, and the
//! continuation of a page that has more names behind it.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::internal::bucket::lifecycle;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

async fn write_at(pools: &ErasureServerPools, object: &str, versioned: bool, when: Timestamp) {
    let mut body = body_of(b"body");
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, object), &mut body, ObjectOptions { versioned, m_time: when, ..Default::default() }).await.unwrap();
}

async fn delete_versioned(pools: &ErasureServerPools, object: &str) {
    pools.delete_object(&Ctx::background(), WRITABLE_BUCKET, object, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
}

fn hadoop_request() -> Ctx {
    let request = crate::internal::logger::ReqInfo {
        user_agent: "Apache-HttpClient/4.5.13 (Hadoop 3.3.4, scala/2.12.15)".to_string(),
        api: "GetObjectListV2".to_string(),
        ..Default::default()
    };
    crate::internal::logger::set_req_info(&Ctx::background(), request)
}

async fn hadoop_list(pools: &ErasureServerPools, ctx: &Ctx, prefix: &str) -> anyhow::Result<ListObjectsInfo> {
    let api: &ErasureServerPools = pools;
    api.list_objects(ctx, ListObjectsArgs { bucket: WRITABLE_BUCKET, prefix, marker: "", delimiter: "/", max_keys: 2 }).await
}

fn names(page: &ListObjectsInfo) -> Vec<String> {
    page.objects.iter().map(|object| object.name.clone()).collect()
}

/// What the listing cache of the node reads from the bucket systems: the lifecycle document of the bucket, which expires
/// every name older than a day.
struct DayRule(Arc<lifecycle::Lifecycle>);

#[async_trait::async_trait]
impl s3lite_metacache::MetacacheHost for DayRule {
    async fn bucket_listing_meta(&self, _: &Ctx, _: &str) -> s3lite_metacache::BucketListingMeta {
        s3lite_metacache::BucketListingMeta { lifecycle: Some(self.0.clone()), ..Default::default() }
    }
}

/// The node whose bucket expires every name older than a day.
fn expiring_pools() -> Arc<ErasureServerPools> {
    let xml = "<LifecycleConfiguration><Rule><ID>age</ID><Status>Enabled</Status><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>";
    let rules = Arc::new(lifecycle::Lifecycle::unmarshal_xml_bytes(xml.as_bytes()).expect("a lifecycle document the S3 layer accepts"));
    listing_writable_pools(1, 4, Arc::new(DayRule(rules))).0
}

/// The expiry workers of the node, stopped: a task handed to them is only counted.
fn stopped_expiry_workers(pools: &Arc<ErasureServerPools>) -> Arc<ExpiryState> {
    let layer: Arc<dyn ObjectLayer> = pools.clone();
    let state = new_expiry_state(Ctx::background().child(), layer, -1, pools.deps.app);
    pools.deps.ilm.set_expiry_state(state.clone());
    state
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hadoop_request_for_a_directory_object_that_was_deleted_answers_an_empty_page() {
    let (pools, _) = writable_pools(1, 4);
    write_at(&pools, "parquet/_SUCCESS", true, at(1_700_000_000)).await;
    write_at(&pools, "parquet/part-0001.parquet", true, at(1_700_000_000)).await;
    delete_versioned(&pools, "parquet/_SUCCESS").await;

    let page = hadoop_list(&pools, &hadoop_request(), "parquet/_SUCCESS/").await.unwrap();

    assert!(page.objects.is_empty() && page.prefixes.is_empty(), "the marker that hides the directory object is the answer: the directory is gone");
    assert!(!page.is_truncated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hadoop_request_that_was_canceled_while_it_looked_for_the_directory_object_ends_with_the_cancellation() {
    let (pools, _) = writable_pools(1, 4);
    let request = hadoop_request().child();
    request.cancel();

    let error = hadoop_list(&pools, &request, "parquet/_SUCCESS/").await.err().expect("the caller is gone");

    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hadoop_listing_leaves_out_the_directories_whose_success_marker_was_deleted() {
    let (pools, _) = writable_pools(1, 4);
    for object in ["data/a/part-0001", "data/b/part-0001", "data/b/_SUCCESS"] {
        write_at(&pools, object, true, at(1_700_000_000)).await;
    }
    delete_versioned(&pools, "data/b/_SUCCESS").await;

    let page = hadoop_list(&pools, &hadoop_request(), "data/").await.unwrap();

    assert!(page.objects.is_empty());
    assert_eq!(page.prefixes, ["data/a/"], "the directory whose marker is deleted is not a directory a client may find non-empty");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hadoop_listing_of_a_directory_whose_own_success_marker_was_deleted_answers_nothing() {
    let (pools, _) = writable_pools(1, 4);
    for object in ["data/_SUCCESS", "data/a/part-0001"] {
        write_at(&pools, object, true, at(1_700_000_000)).await;
    }
    delete_versioned(&pools, "data/_SUCCESS").await;

    let page = hadoop_list(&pools, &hadoop_request(), "data/").await.unwrap();

    assert!(page.objects.is_empty() && page.prefixes.is_empty(), "{:?} {:?}", names(&page), page.prefixes);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_for_one_name_that_the_bucket_rule_has_expired_answers_an_empty_page_and_queues_the_expiry() {
    let pools = expiring_pools();
    let workers = stopped_expiry_workers(&pools);
    write_at(&pools, "old.txt", false, at(1_700_000_000)).await;
    write_at(&pools, "new.txt", false, Timestamp::now()).await;

    let api: &ErasureServerPools = &pools;
    let expired = api.list_objects(&Ctx::background(), ListObjectsArgs { bucket: WRITABLE_BUCKET, prefix: "old.txt", marker: "", delimiter: "", max_keys: 1 }).await.unwrap();
    assert!(expired.objects.is_empty(), "an object the rule expired is not listed: {:?}", names(&expired));
    assert_eq!(workers.stats.missed_tasks(), 1, "its expiry was handed to the workers");

    let fresh = api.list_objects(&Ctx::background(), ListObjectsArgs { bucket: WRITABLE_BUCKET, prefix: "new.txt", marker: "", delimiter: "", max_keys: 1 }).await.unwrap();
    assert_eq!(names(&fresh), ["new.txt"], "an object that is not due is listed");
    assert_eq!(workers.stats.missed_tasks(), 1, "and nothing was queued for it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hadoop_request_for_a_directory_object_the_bucket_rule_has_expired_answers_an_empty_page_and_queues_the_expiry() {
    let pools = expiring_pools();
    let workers = stopped_expiry_workers(&pools);
    write_at(&pools, "parquet/_SUCCESS", false, at(1_700_000_000)).await;

    let page = hadoop_list(&pools, &hadoop_request(), "parquet/_SUCCESS/").await.unwrap();

    assert!(page.objects.is_empty() && page.prefixes.is_empty());
    assert_eq!(workers.stats.missed_tasks(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_that_continues_a_listing_stops_at_the_names_the_caller_asked_for_and_says_that_more_follow() {
    let (pools, _) = writable_pools(1, 4);
    for object in ["a.txt", "b.txt", "c.txt"] {
        write_at(&pools, object, false, at(1_700_000_000)).await;
    }
    let api: &ErasureServerPools = &pools;
    let first = api.list_objects(&Ctx::background(), ListObjectsArgs { bucket: WRITABLE_BUCKET, prefix: "", marker: "", delimiter: "", max_keys: 1 }).await.unwrap();
    assert_eq!(names(&first), ["a.txt"]);

    let second = api.list_objects(&Ctx::background(), ListObjectsArgs { bucket: WRITABLE_BUCKET, prefix: "", marker: &first.next_marker, delimiter: "", max_keys: 1 }).await.unwrap();

    assert_eq!(names(&second), ["b.txt"], "the page holds one name although the drives answered with the next one too");
    assert!(second.is_truncated);
    assert!(!second.next_marker.is_empty(), "and the caller can go on after it");
}
