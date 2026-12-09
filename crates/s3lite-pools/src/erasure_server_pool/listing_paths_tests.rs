//! The listing of a bucket over drives that are all in memory: the page of names, the marker that continues
//! it, the prefixes a delimiter groups, and the requests that answer without walking the drives at all.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;

mod listing_answers;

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

// --- the second listing version -----------------------------------------

async fn list_v2(pools: &ErasureServerPools, prefix: &str, token: &str, start_after: &str, max_keys: i32) -> ListObjectsV2Info {
    let ctx = Ctx::background();
    let api: &ErasureServerPools = pools;
    let args = ListObjectsV2Args { bucket: WRITABLE_BUCKET, prefix, continuation_token: token, delimiter: "", max_keys, fetch_owner: false, start_after };
    api.list_objects_v2(&ctx, args).await.unwrap()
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
