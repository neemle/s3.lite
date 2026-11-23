//! The request a listing is made from: a delimiter that is not a slash, a bucket that cannot exist, and the listing of a
//! bucket of the system, whose caches are never kept.
use s3lite_services::cmd::ErasureServerPoolsMetacacheServerPool1;
use crate::fixture::{BUCKET, Cluster};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ListObjectsArgs;
use s3lite_services::cmd::ListPathOptions;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delimiter_other_than_the_slash_groups_the_names_by_it_over_the_whole_bucket() {
    let cluster = Cluster::start_unversioned("lg-args-delimiter", 1).await;
    for key in ["a-1", "a-2", "b", "dir/c-3"] {
        cluster.put_null(0, key, 60).await;
    }
    let page = cluster.objects().list_objects(&Ctx::background(), ListObjectsArgs { bucket: BUCKET, prefix: "", marker: "", delimiter: "-", max_keys: 100 }).await.expect("a page");
    let objects: Vec<&str> = page.objects.iter().map(|object| object.name.as_str()).collect();
    assert_eq!(objects, ["b"], "the names that hold the delimiter are grouped");
    assert_eq!(page.prefixes, ["a-", "dir/c-"], "the whole bucket is scanned, not only its first level");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_name_that_cannot_exist_is_refused_before_anything_is_listed() {
    let cluster = Cluster::start_unversioned("lg-args-bucket", 1).await;
    for bucket in ["a", "Not_A_Bucket", ""] {
        let refused = cluster.objects().list_objects(&Ctx::background(), ListObjectsArgs { bucket, prefix: "", marker: "", delimiter: "", max_keys: 10 }).await;
        assert!(refused.is_err(), "{bucket:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bucket_of_the_system_is_listed_without_a_cache_whatever_the_request_says() {
    let cluster = Cluster::start_unversioned("lg-args-system", 1).await;
    let pools = cluster.pools().arc();
    let meta = pools.sys().meta().to_string();
    let mut options = ListPathOptions { bucket: meta, limit: 100, ask_disks: "strict".to_string(), create: true, id: "6b9f2c1e-7a53-4f0e-9a41-0d2c3b4a5f60".to_string(), ..Default::default() };
    let (entries, outcome) = pools.list_path(&Ctx::background(), &mut options).await;
    assert!(outcome.as_ref().is_none_or(s3lite_errkit::is_stream_end), "{outcome:?}");
    assert!(options.transient && !options.create, "a listing of the system is never kept");
    let names: Vec<String> = entries.entries.0.iter().map(|entry| entry.name.clone()).collect();
    assert!(!names.is_empty(), "the system bucket holds the configuration and the buckets' metadata");
}
