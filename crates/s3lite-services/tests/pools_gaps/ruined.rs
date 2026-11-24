//! Objects whose metadata is garbage on every drive of their pool: what a listing, a listing of the versions and a heal of the
//! bucket make of them, and that the objects next to them stay served.
use crate::fixture::{BUCKET, Cluster, DRIVES, payload};
use futures::FutureExt;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::*;
use s3lite_services::admin_types;
use s3lite_services::cmd::*;
use std::sync::Arc;

/// The metadata of the object is garbage on every drive of the pool.
fn ruin(cluster: &Cluster, pool: usize, object: &str) {
    for drive in 0..DRIVES {
        let path = std::path::Path::new(&cluster.drive_paths()[pool * DRIVES + drive]).join(BUCKET).join(object).join("xl.meta");
        std::fs::write(path, vec![0xA5u8; 64]).expect("the metadata of the drive");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_whose_entry_does_not_decode_fails_and_the_heal_of_the_bucket_still_visits_the_entry_by_its_name() {
    let cluster = Cluster::start("pg3-ruined", 2).await;
    cluster.put_in(0, "bad", &payload(300), ObjectOptions::default()).await;
    cluster.put_in(0, "good", &payload(300), ObjectOptions::default()).await;
    ruin(&cluster, 0, "bad");
    let (objects, ctx) = (cluster.objects().clone(), Ctx::background());

    let latest = objects.list_objects(&ctx, ListObjectsArgs { bucket: BUCKET, prefix: "", marker: "", delimiter: "", max_keys: 100 }).await;
    eprintln!("latest versions: {:?}", latest.as_ref().map(|page| page.objects.len()));
    let versions = objects.list_object_versions(&ctx, ListVersionsArgs { bucket: BUCKET, prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 100 }).await;
    eprintln!("all versions: {:?}", versions.as_ref().map(|page| page.objects.len()));
    assert!(latest.is_err() || versions.is_err(), "an entry that does not decode is not listed silently");

    let seen = Arc::new(parking_lot::Mutex::new(Vec::<(String, String)>::new()));
    let visitor: HealObjectFn = {
        let seen = seen.clone();
        Arc::new(move |_bucket: String, object: String, version: String, _mode| {
            let seen = seen.clone();
            async move {
                seen.lock().push((object, version));
                Ok(())
            }
            .boxed()
        })
    };
    let removing = admin_types::HealOpts { recursive: true, remove: true, ..Default::default() };
    objects.heal_objects(&ctx, BucketPrefix::new(BUCKET, ""), removing, visitor).await.expect("the heal");
    let seen = seen.lock().clone();
    assert!(seen.contains(&("bad".to_string(), String::new())), "the entry is healed as a whole: {seen:?}");
    assert!(seen.iter().any(|(object, _)| object == "good"), "{seen:?}");
}
