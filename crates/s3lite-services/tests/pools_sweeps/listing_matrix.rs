//! The listings of the object layer with every combination of the arguments of a request (prefix, delimiter, marker, page size,
//! a canceled context), on every layout of the pools.
use crate::fixture::{BUCKET, Cluster, V1, payload};
use crate::layouts::{LAYOUTS, prepared};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ListObjectsArgs, ListObjectsV2Args, ListVersionsArgs, ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_testkit::services_server::reader_of;

const PREFIXES: [&str; 7] = ["", "b/", "a", "dir/", "_SUCCESS/", "dir/sub/", "none/"];
const DELIMITERS: [&str; 2] = ["", "/"];
const PAGES: [i32; 4] = [1, 2, 3, 1000];
const MARKERS: [&str; 4] = ["", "a", "b/c", "zzz"];

async fn more_objects(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    for name in ["dir/one", "dir/sub/two", "dir/sub/three", "_SUCCESS/part", "dir/"] {
        let _ = objects.put_object(&ctx, ObjectRef::new(BUCKET, name), reader_of(&payload(100)), ObjectOptions::default()).await;
    }
}

async fn list_with(cluster: &Cluster, canceled: bool) {
    let objects = cluster.objects();
    for prefix in PREFIXES {
        for delimiter in DELIMITERS {
            for max_keys in PAGES {
                for marker in MARKERS {
                    let ctx = Ctx::background();
                    if canceled {
                        ctx.cancel();
                    }
                    let _ = objects.list_objects(&ctx, ListObjectsArgs { bucket: BUCKET, prefix, marker, delimiter, max_keys }).await;
                    let _ = objects.list_objects_v2(&ctx, ListObjectsV2Args { bucket: BUCKET, prefix, continuation_token: "", delimiter, max_keys, fetch_owner: true, start_after: marker }).await;
                    for version_marker in ["", V1] {
                        let _ = objects.list_object_versions(&ctx, ListVersionsArgs { bucket: BUCKET, prefix, marker, version_marker, delimiter, max_keys }).await;
                    }
                }
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_combination_of_the_arguments_of_a_listing_on_every_layout() {
    let cluster = Cluster::start("listing-matrix", 2).await;
    for (_name, layout) in LAYOUTS {
        prepared(&cluster, layout).await;
        more_objects(&cluster).await;
        list_with(&cluster, false).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_canceled_listing_with_every_combination_of_arguments() {
    let cluster = Cluster::start("listing-matrix-canceled", 2).await;
    prepared(&cluster, LAYOUTS[2].1).await;
    more_objects(&cluster).await;
    list_with(&cluster, true).await;
}
