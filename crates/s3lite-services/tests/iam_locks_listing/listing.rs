//! Listing through the object layer over real drives: pages, prefixes, delimiters, markers, several pools, and the walk of
//! the drives that sits below (legacy metadata, directory objects, forwarding, limits).
use crate::server::TestServer;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::{ListObjectsArgs, ListObjectsV2Args, ListVersionsArgs};
use s3lite_services::cmd::{ApplyArgs, ConfigApplier};

fn ctx() -> Ctx {
    Ctx::background()
}

async fn filled_server(tag: &str, pools: usize) -> TestServer {
    let server = TestServer::start_pools(tag, pools).await;
    server.make_bucket("data").await;
    for key in ["a/1", "a/2", "a/sub/3", "b/1", "c", "d/e/f/g"] {
        server.put_object("data", key, key.as_bytes()).await;
    }
    server
}

async fn keys_v2(server: &TestServer, prefix: &str, delimiter: &str, max_keys: i32, token: &str) -> (Vec<String>, Vec<String>, String) {
    let listed = server.objects().list_objects_v2(&ctx(), ListObjectsV2Args { bucket: "data", prefix, continuation_token: token, delimiter, max_keys, fetch_owner: false, start_after: "" }).await.expect("listing");
    (listed.objects.iter().map(|object| object.name.clone()).collect(), listed.prefixes.clone(), listed.next_continuation_token.clone())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_is_listed_whole_by_prefix_and_by_delimiter() {
    let server = filled_server("listing-basic", 1).await;
    let (objects, prefixes, _) = keys_v2(&server, "", "", 1000, "").await;
    assert_eq!(objects, ["a/1", "a/2", "a/sub/3", "b/1", "c", "d/e/f/g"]);
    assert!(prefixes.is_empty());
    let (objects, prefixes, _) = keys_v2(&server, "", "/", 1000, "").await;
    assert_eq!((objects, prefixes), (vec!["c".to_string()], vec!["a/".to_string(), "b/".to_string(), "d/".to_string()]));
    let (objects, prefixes, _) = keys_v2(&server, "a/", "/", 1000, "").await;
    assert_eq!((objects, prefixes), (vec!["a/1".to_string(), "a/2".to_string()], vec!["a/sub/".to_string()]));
    let (objects, _, _) = keys_v2(&server, "a/s", "", 1000, "").await;
    assert_eq!(objects, ["a/sub/3"]);
    let (objects, _, _) = keys_v2(&server, "zzz", "", 1000, "").await;
    assert!(objects.is_empty());
    let (objects, prefixes, _) = keys_v2(&server, "/", "/", 1000, "").await;
    assert!(objects.is_empty() && prefixes.is_empty(), "a prefix that starts with the separator lists nothing");
    let (objects, _, _) = keys_v2(&server, "", "", 0, "").await;
    assert!(objects.is_empty(), "no keys asked for");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pages_continue_from_the_token_of_the_page_before() {
    let server = filled_server("listing-pages", 1).await;
    let mut seen = Vec::new();
    let mut token = String::new();
    for _ in 0..10 {
        let (objects, _, next) = keys_v2(&server, "", "", 2, &token).await;
        seen.extend(objects);
        if next.is_empty() {
            break;
        }
        token = next;
    }
    assert_eq!(seen, ["a/1", "a/2", "a/sub/3", "b/1", "c", "d/e/f/g"]);

    let listed = server.objects().list_objects(&ctx(), ListObjectsArgs { bucket: "data", prefix: "", marker: "a/2", delimiter: "", max_keys: 1000 }).await.unwrap();
    assert_eq!(listed.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), ["a/sub/3", "b/1", "c", "d/e/f/g"]);
    let outside = server.objects().list_objects(&ctx(), ListObjectsArgs { bucket: "data", prefix: "b/", marker: "a/2", delimiter: "", max_keys: 1000 }).await.unwrap();
    assert_eq!(outside.objects.len(), 1, "a marker before the prefix is ignored");
    let beyond = server.objects().list_objects(&ctx(), ListObjectsArgs { bucket: "data", prefix: "a/", marker: "b/1", delimiter: "", max_keys: 1000 }).await.unwrap();
    assert!(beyond.objects.is_empty(), "a marker outside the prefix lists nothing");
    assert!(server.objects().list_objects(&ctx(), ListObjectsArgs { bucket: "missing", prefix: "", marker: "", delimiter: "", max_keys: 10 }).await.is_err());
    assert!(server.objects().list_objects(&ctx(), ListObjectsArgs { bucket: "missing", prefix: "/", marker: "", delimiter: "/", max_keys: 10 }).await.is_err());
    let versions = server.objects().list_object_versions(&ctx(), ListVersionsArgs { bucket: "data", prefix: "a/", marker: "", version_marker: "", delimiter: "", max_keys: 100 }).await.unwrap();
    assert_eq!(versions.objects.len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_listing_of_several_pools_is_one_sorted_stream() {
    let server = filled_server("listing-pools", 2).await;
    for key in ["a/0", "b/2", "e"] {
        server.put_object("data", key, b"x").await;
    }
    let (objects, _, _) = keys_v2(&server, "", "", 1000, "").await;
    let mut expected: Vec<String> = ["a/0", "a/1", "a/2", "a/sub/3", "b/1", "b/2", "c", "d/e/f/g", "e"].iter().map(|key| key.to_string()).collect();
    expected.sort();
    assert_eq!(objects, expected);
    let (objects, prefixes, _) = keys_v2(&server, "", "/", 1000, "").await;
    assert_eq!((objects, prefixes), (vec!["c".to_string(), "e".to_string()], vec!["a/".to_string(), "b/".to_string(), "d/".to_string()]));
}

const EXPIRE_A_PREFIX: &str = r#"<LifecycleConfiguration><Rule><ID>expire-a</ID><Status>Enabled</Status><Filter><Prefix>a/</Prefix></Filter><Expiration><Date>2020-01-01T00:00:00Z</Date></Expiration></Rule></LifecycleConfiguration>"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn objects_the_lifecycle_rules_expire_are_left_out_of_a_listing_but_not_out_of_the_versions() {
    let server = filled_server("listing-lifecycle", 1).await;
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata");
    metadata.update(&ctx(), "data", s3lite_services::cmd::BUCKET_LIFECYCLE_CONFIG, EXPIRE_A_PREFIX.as_bytes().to_vec()).await.unwrap();

    let (objects, _, _) = keys_v2(&server, "", "", 1000, "").await;
    assert_eq!(objects, ["b/1", "c", "d/e/f/g"], "the expired objects are not listed");
    let versions = server.objects().list_object_versions(&ctx(), ListVersionsArgs { bucket: "data", prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 100 }).await.unwrap();
    assert_eq!(versions.objects.len(), 6, "a listing of versions shows everything");
}

async fn apply_api_setting(server: &TestServer, line: &str) {
    let defaults = s3lite_services::internal::config::DEFAULT_KVS.read().clone();
    let mut config = s3lite_services::internal::config::new();
    config.set_kvs(line, &defaults).unwrap();
    let ctx = ctx();
    ConfigApplier::new(server.app).apply_with(&ApplyArgs { ctx: &ctx, server_config: &config, drive_counts: vec![4], legacy: false }, s3lite_services::internal::config::API_SUB_SYS).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_listing_is_the_same_for_every_number_of_drives_it_asks() {
    let server = filled_server("listing-quorum", 1).await;
    for quorum in ["strict", "optimal", "reduced", "disk", "auto"] {
        apply_api_setting(&server, &format!("api list_quorum={quorum}")).await;
        let (objects, _, _) = keys_v2(&server, "", "", 1000, "").await;
        assert_eq!(objects, ["a/1", "a/2", "a/sub/3", "b/1", "c", "d/e/f/g"], "list_quorum={quorum}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pages_of_a_large_bucket_continue_across_the_blocks_of_the_cache() {
    use futures::StreamExt as _;
    let server = TestServer::start("listing-blocks").await;
    server.make_bucket("big").await;
    let names: Vec<String> = (0..5200).map(|index| format!("object-{index:05}")).collect();
    futures::stream::iter(names.iter()).for_each_concurrent(32, |name| async { drop(server.put_object("big", name, b"x").await) }).await;

    let mut seen: Vec<String> = Vec::new();
    let mut token = String::new();
    for _ in 0..20 {
        let listed = server.objects().list_objects_v2(&ctx(), ListObjectsV2Args { bucket: "big", prefix: "", continuation_token: &token, delimiter: "", max_keys: 1000, fetch_owner: false, start_after: "" }).await.expect("page");
        seen.extend(listed.objects.iter().map(|object| object.name.clone()));
        if listed.next_continuation_token.is_empty() {
            break;
        }
        token = listed.next_continuation_token;
    }
    assert_eq!(seen, names, "every object once, in order, over the two blocks of the cache");
}
