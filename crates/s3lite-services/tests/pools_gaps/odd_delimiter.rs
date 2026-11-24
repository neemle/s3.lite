//! Listings whose delimiter is not the slash: the objects that share a prefix up to the delimiter are one prefix of the page.
use crate::fixture::{BUCKET, Cluster, payload};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::*;

#[tokio::test(flavor = "multi_thread")]
async fn objects_that_share_a_prefix_up_to_a_delimiter_that_is_not_a_slash_are_one_prefix() {
    let cluster = Cluster::start("pg3-odd-delimiter", 2).await;
    for (pool, name) in [(0, "a-1"), (0, "a-2"), (1, "a-3"), (1, "b"), (0, "c-1")] {
        cluster.put_in(pool, name, &payload(100), ObjectOptions::default()).await;
    }
    let (objects, ctx) = (cluster.objects(), Ctx::background());

    let page = objects.list_objects(&ctx, ListObjectsArgs { bucket: BUCKET, prefix: "", marker: "", delimiter: "-", max_keys: 100 }).await.expect("a page");
    assert_eq!(page.prefixes, ["a-", "c-"], "{:?}", page.prefixes);
    assert_eq!(page.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), ["b"]);

    let versions = objects.list_object_versions(&ctx, ListVersionsArgs { bucket: BUCKET, prefix: "", marker: "", version_marker: "", delimiter: "-", max_keys: 100 }).await.expect("a page");
    assert_eq!(versions.prefixes, ["a-", "c-"], "{:?}", versions.prefixes);
}
