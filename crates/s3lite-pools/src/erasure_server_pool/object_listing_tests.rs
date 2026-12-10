//! The requests a listing answers without walking the drives, and what ILM does to the names a listing meets: a
//! directory that a Hadoop client marks with a delete marker, a name the bucket rule has already expired, and the
//! continuation of a page that has more names behind it.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::internal::bucket::lifecycle;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

mod hadoop_and_marker_listings;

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

fn listed(page: &ListObjectsInfo) -> (Vec<String>, Vec<String>, bool) {
    (names(page), page.prefixes.clone(), page.is_truncated)
}

fn request_of(user_agent: &str) -> Ctx {
    let request = crate::internal::logger::ReqInfo { user_agent: user_agent.to_string(), api: "GetObjectListV2".to_string(), ..Default::default() };
    crate::internal::logger::set_req_info(&Ctx::background(), request)
}
