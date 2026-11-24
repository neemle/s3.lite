//! A listing that is read page by page while the blocks of its cache on the drives are removed, garbled or cut: the stream of
//! the cache has to wait, retry, fall back to a new scan or give up.
use crate::fixture::{BUCKET, Cluster, DRIVES};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ListObjectsV2Args, ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_testkit::drive_states::{CacheDamage, Drives};
use s3lite_testkit::services_server::reader_of;

pub(crate) async fn fill(cluster: &Cluster, count: usize) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    for number in 0..count {
        let name = format!("page/{number:03}");
        let _ = objects.put_object(&ctx, ObjectRef::new(BUCKET, &name), reader_of(b"listed"), ObjectOptions::default()).await;
    }
}

/// Reads the listing page by page; after the first page the cache is damaged.
pub(crate) async fn read_pages(cluster: &Cluster, damage: Option<(CacheDamage, &[usize])>, per_page: i32) -> usize {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let mut token = String::new();
    let mut seen = 0;
    for page in 0..12 {
        let args = ListObjectsV2Args { bucket: BUCKET, prefix: "page/", continuation_token: &token, delimiter: "", max_keys: per_page, fetch_owner: false, start_after: "" };
        let Ok(listed) = objects.list_objects_v2(&ctx, args).await else { break };
        seen += listed.objects.len();
        if page == 0 {
            if let Some((kind, drives)) = damage {
                Drives::of(&cluster.drive_paths()).damage_cache(kind, drives);
            }
        }
        if !listed.is_truncated {
            break;
        }
        token = listed.next_continuation_token.clone();
    }
    seen
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_whose_cache_is_damaged_between_two_pages_still_ends() {
    let cluster = Cluster::start("cache-listing", 2).await;
    fill(&cluster, 40).await;
    let everything: Vec<usize> = (0..2 * DRIVES).collect();
    let one_pool: Vec<usize> = (0..DRIVES).collect();
    let healthy = read_pages(&cluster, None, 7).await;
    assert!(healthy > 0);
    for kind in [CacheDamage::Remove, CacheDamage::Garble, CacheDamage::Cut] {
        for drives in [&everything[..1], &one_pool[..], &everything[..]] {
            read_pages(&cluster, Some((kind, drives)), 7).await;
            read_pages(&cluster, Some((kind, drives)), 3).await;
        }
    }
}

/// Files that no put left: a legacy `xl.json`, a stray file, a cut `xl.meta`, an `xl.meta` that is garbage.
fn plant_strays(cluster: &Cluster, drives: &[usize]) {
    let planted = Drives::of(&cluster.drive_paths());
    planted.plant(drives, BUCKET, "legacy/xl.json", br#"{"version":"1.0.1","format":"xl"}"#);
    planted.plant(drives, BUCKET, "stray/readme.txt", b"hello");
    planted.plant(drives, BUCKET, "cut/xl.meta", b"XL2 ");
    planted.plant(drives, BUCKET, "garbage/xl.meta", b"this is no metadata at all");
    planted.plant(drives, BUCKET, "root-file", b"a file in the root of the bucket");
}

#[tokio::test(flavor = "multi_thread")]
async fn files_that_no_put_left_are_walked_listed_and_healed() {
    let cluster = Cluster::start("planted", 2).await;
    fill(&cluster, 10).await;
    let all: Vec<usize> = (0..2 * DRIVES).collect();
    for drives in [&all[..1], &all[..DRIVES], &all[..]] {
        plant_strays(&cluster, drives);
        crate::scenarios::walks(&cluster).await;
        crate::scenarios::listings(&cluster).await;
        crate::scenarios::healing(&cluster).await;
        crate::scenarios::reads(&cluster).await;
        read_pages(&cluster, None, 3).await;
    }
}
