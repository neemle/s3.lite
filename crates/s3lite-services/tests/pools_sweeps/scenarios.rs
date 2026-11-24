//! One scenario of the object layer per file of work: they ignore what they answer, the sweep only wants the calls made.
use crate::fixture::{BUCKET, Cluster, V1, V2, payload};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ReadRequest, BucketOptions, DeleteBucketOptions, ListObjectsV2Args, ListVersionsArgs, MakeBucketOptions, ObjectLayer, ObjectOptions, ObjectRef, PartRef, UploadRef};
use s3lite_services::admin_types;
use s3lite_testkit::drive_faults::Op;
use s3lite_testkit::services_server::reader_of;
use tokio::io::AsyncReadExt;

pub const OPS: [Op; 11] = [Op::CheckParts, Op::CheckPartsCorrupt, Op::CreateFile, Op::DeleteVersion, Op::DiskInfo, Op::ReadVersion, Op::ReadXl, Op::RenameData, Op::RenameFile, Op::UpdateMetadata, Op::WriteMetadata];

fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// The objects every scenario starts from: two versions of "a", one of "b/c", and a delete marker on "gone".
pub async fn set_up(cluster: &Cluster) {
    let ctx = Ctx::background();
    let objects = cluster.objects();
    for (name, version) in [("a", V1), ("a", V2), ("b/c", V1), ("gone", V1)] {
        let options = ObjectOptions { versioned: true, version_id: version.to_string(), ..Default::default() };
        let _ = objects.put_object(&ctx, ObjectRef::new(BUCKET, name), reader_of(&payload(3000)), options).await;
    }
    let big = ObjectOptions { versioned: true, version_id: V1.to_string(), ..Default::default() };
    let _ = objects.put_object(&ctx, ObjectRef::new(BUCKET, "big"), reader_of(&payload(300_000)), big).await;
    let _ = objects.delete_object(&ctx, BUCKET, "gone", versioned()).await;
}

pub async fn writes(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let _ = objects.put_object(&ctx, ObjectRef::new(BUCKET, "fresh"), reader_of(&payload(2000)), versioned()).await;
    let _ = objects.put_object(&ctx, ObjectRef::new(BUCKET, "a"), reader_of(&payload(10)), versioned()).await;
    let _ = objects.put_object(&ctx, ObjectRef::new(BUCKET, "big"), reader_of(&payload(300_000)), ObjectOptions::default()).await;
}

pub async fn reads(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    for (name, version) in [("a", ""), ("a", V1), ("b/c", ""), ("gone", ""), ("missing", "")] {
        let _ = objects.get_object_info(&ctx, BUCKET, name, ObjectOptions { version_id: version.to_string(), ..Default::default() }).await;
    }
    let _ = objects.get_object_tags(&ctx, BUCKET, "a", ObjectOptions::default()).await;
}

pub async fn data_reads(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    for (name, version) in [("a", ""), ("a", V1), ("b/c", "")] {
        let options = ObjectOptions { version_id: version.to_string(), ..Default::default() };
        let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
        if let Ok(mut reader) = objects.get_object_n_info(&ctx, ObjectRef::new(BUCKET, name), request, options).await {
            let mut content = Vec::new();
            let _ = reader.reader.read_to_end(&mut content).await;
        }
    }
}

pub async fn tagging(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let _ = objects.put_object_tags(&ctx, ObjectRef::new(BUCKET, "a"), "team=blue", ObjectOptions::default()).await;
    let _ = objects.put_object_tags(&ctx, ObjectRef::new(BUCKET, "a"), "team=blue", ObjectOptions { version_id: V1.to_string(), ..Default::default() }).await;
    let _ = objects.get_object_tags(&ctx, BUCKET, "a", ObjectOptions::default()).await;
    let _ = objects.delete_object_tags(&ctx, BUCKET, "a", ObjectOptions::default()).await;
    let _ = objects.put_object_metadata(&ctx, BUCKET, "b/c", ObjectOptions { version_id: V1.to_string(), user_defined: [("x-amz-meta-k".to_string(), "v".to_string())].into_iter().collect(), ..Default::default() }).await;
}

pub async fn bulk_deletes(cluster: &Cluster) {
    use s3lite_services::cmd::{ObjectToDelete, ObjectV};
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let target = |name: &str, version: &str| ObjectToDelete { object_v: ObjectV { object_name: name.into(), version_id: version.into() }, ..Default::default() };
    let _ = objects.delete_objects(&ctx, BUCKET, vec![target("a", V1), target("b/c", ""), target("missing", ""), target("gone", V1)], versioned()).await;
}

pub async fn deletes(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let _ = objects.delete_object(&ctx, BUCKET, "a", versioned()).await;
    let _ = objects.delete_object(&ctx, BUCKET, "b/c", ObjectOptions { versioned: true, version_id: V1.to_string(), ..Default::default() }).await;
    let _ = objects.delete_object(&ctx, BUCKET, "gone", ObjectOptions { versioned: true, version_id: V1.to_string(), ..Default::default() }).await;
    let _ = objects.delete_object(&ctx, BUCKET, "missing", versioned()).await;
}

pub async fn listings(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let _ = objects.list_objects_v2(&ctx, ListObjectsV2Args { bucket: BUCKET, prefix: "", continuation_token: "", delimiter: "/", max_keys: 100, fetch_owner: false, start_after: "" }).await;
    let _ = objects.list_objects_v2(&ctx, ListObjectsV2Args { bucket: BUCKET, prefix: "b/", continuation_token: "", delimiter: "", max_keys: 1, fetch_owner: false, start_after: "" }).await;
    let _ = objects.list_object_versions(&ctx, ListVersionsArgs { bucket: BUCKET, prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 100 }).await;
    let _ = objects.list_buckets(&ctx, BucketOptions::default()).await;
    let _ = objects.get_bucket_info(&ctx, BUCKET, BucketOptions::default()).await;
}

pub async fn uploads(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let Ok(started) = objects.new_multipart_upload(&ctx, BUCKET, "multi", ObjectOptions::default()).await else { return };
    let upload = UploadRef::new(BUCKET, "multi", &started.upload_id);
    let _ = objects.put_object_part(&ctx, PartRef { upload: UploadRef::new(BUCKET, "multi", &started.upload_id), part_id: 1 }, reader_of(&payload(5000)), ObjectOptions::default()).await;
    let _ = objects.abort_multipart_upload(&ctx, upload, ObjectOptions::default()).await;
}

pub async fn completed_uploads(cluster: &Cluster) {
    use s3lite_types::cmd::CompletePart;
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let Ok(started) = objects.new_multipart_upload(&ctx, BUCKET, "assembled", versioned()).await else { return };
    let mut parts = Vec::new();
    for number in 1..=2 {
        let part = PartRef { upload: UploadRef::new(BUCKET, "assembled", &started.upload_id), part_id: number };
        if let Ok(stored) = objects.put_object_part(&ctx, part, reader_of(&payload(5_300_000)), ObjectOptions::default()).await {
            parts.push(CompletePart { part_number: stored.part_number, e_tag: stored.e_tag.clone(), ..Default::default() });
        }
    }
    let _ = objects.complete_multipart_upload(&ctx, UploadRef::new(BUCKET, "assembled", &started.upload_id), parts, versioned()).await;
}

pub async fn tier_history(cluster: &Cluster) {
    use s3lite_services::cmd::TierRemoteTuple;
    let (ctx, pools) = (Ctx::background(), cluster.pools());
    let tuple = TierRemoteTuple { tier: "WARM".to_string(), object: "remote-key".to_string(), version_id: String::new() };
    for object in ["a", "big", "missing"] {
        let _ = pools.read_tier_history(&ctx, BUCKET, object).await;
        let _ = pools.tier_ownership(&ctx, BUCKET, object, tuple.clone()).await;
        let _ = pools.delete_tier_tuple(&ctx, BUCKET, object, tuple.clone()).await;
    }
}

/// Uploads that were started in the second pool and are driven through the node.
pub async fn foreign_uploads(cluster: &Cluster) {
    use s3lite_ports::cmd::PartsPage;
    use s3lite_types::cmd::CompletePart;
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let pool = cluster.pools().server_pools[1].clone();
    for (name, finish) in [("foreign-complete", true), ("foreign-abort", false)] {
        let Ok(started) = pool.new_multipart_upload(&ctx, BUCKET, name, ObjectOptions::default()).await else { continue };
        let upload = || UploadRef::new(BUCKET, name, &started.upload_id);
        let part = PartRef { upload: upload(), part_id: 1 };
        let stored = objects.put_object_part(&ctx, part, reader_of(&payload(5_000)), ObjectOptions::default()).await;
        let _ = objects.list_object_parts(&ctx, upload(), PartsPage { part_number_marker: 0, max_parts: 10 }, ObjectOptions::default()).await;
        let _ = objects.get_multipart_info(&ctx, upload(), ObjectOptions::default()).await;
        if finish {
            let parts = stored.into_iter().map(|stored| CompletePart { part_number: stored.part_number, e_tag: stored.e_tag.clone(), ..Default::default() }).collect();
            let _ = objects.complete_multipart_upload(&ctx, upload(), parts, ObjectOptions::default()).await;
        } else {
            let _ = objects.abort_multipart_upload(&ctx, upload(), ObjectOptions::default()).await;
        }
    }
}

/// Copies of an object onto itself that only change its metadata (what a copy with a REPLACE directive does).
pub async fn metadata_copies(cluster: &Cluster) {
    use s3lite_ports::cmd::CopySpec;
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    for (name, version) in [("a", ""), ("a", V1), ("b/c", ""), ("gone", ""), ("missing", "")] {
        let src_opts = ObjectOptions { version_id: version.to_string(), ..Default::default() };
        let Ok(mut info) = objects.get_object_info(&ctx, BUCKET, name, src_opts.clone()).await else { continue };
        info.metadata_only = true;
        info.user_defined.insert("x-amz-meta-copied".to_string(), "yes".to_string());
        let dst_opts = ObjectOptions { versioned: true, version_id: version.to_string(), ..Default::default() };
        let spec = CopySpec { src_bucket: BUCKET, src_object: name, dst_bucket: BUCKET, dst_object: name, src_info: info, src_opts, dst_opts };
        let _ = objects.copy_object(&ctx, spec).await;
    }
}

/// Requests that name things the layer refuses or handles specially: invalid names, the system bucket, a bucket that exists,
/// options that skip the lock or force a creation.
pub async fn inputs(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let meta = objects.sys_dirs().meta().to_string();
    for (bucket, options) in [
        ("Bad_Name", MakeBucketOptions::default()),
        ("ab", MakeBucketOptions::default()),
        (BUCKET, MakeBucketOptions::default()),
        (BUCKET, MakeBucketOptions { force_create: true, ..Default::default() }),
        ("nolock", MakeBucketOptions { no_lock: true, ..Default::default() }),
        ("locked", MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() }),
        (meta.as_str(), MakeBucketOptions::default()),
    ] {
        let _ = objects.make_bucket(&ctx, bucket, options).await;
    }
    for (bucket, options) in [("nolock", DeleteBucketOptions { no_lock: true, ..Default::default() }), ("locked", DeleteBucketOptions { force: true, no_recreate: true, ..Default::default() }), (BUCKET, DeleteBucketOptions::default()), ("ghost", DeleteBucketOptions::default())] {
        let _ = objects.delete_bucket(&ctx, bucket, options).await;
    }
    let long = "x".repeat(1100);
    for name in ["", "a//b", "../escape", long.as_str(), "dir/", "with space", "dot/./dot"] {
        let _ = objects.put_object(&ctx, ObjectRef::new(BUCKET, name), reader_of(&payload(10)), ObjectOptions::default()).await;
        let _ = objects.get_object_info(&ctx, BUCKET, name, ObjectOptions::default()).await;
        let _ = objects.delete_object(&ctx, BUCKET, name, ObjectOptions::default()).await;
    }
    let _ = objects.put_object(&ctx, ObjectRef::new("missing-bucket", "a"), reader_of(&payload(10)), ObjectOptions::default()).await;
    let _ = objects.get_object_info(&ctx, "missing-bucket", "a", ObjectOptions::default()).await;
    let _ = objects.get_object_info(&ctx, BUCKET, "a", ObjectOptions { version_id: "not-a-uuid".to_string(), ..Default::default() }).await;
    let _ = objects.delete_object(&ctx, BUCKET, "a", ObjectOptions { versioned: true, version_id: "not-a-uuid".to_string(), ..Default::default() }).await;
}

/// Walks of the bucket: a reader that goes away after the first entry, a canceled walk, a limit, a marker, latest versions only.
pub async fn walks(cluster: &Cluster) {
    use s3lite_ports::cmd::{BucketPrefix, WalkOptions};
    let objects = cluster.objects();
    let runs = [
        (WalkOptions::default(), false, false),
        (WalkOptions { latest_only: true, limit: 2, ..Default::default() }, false, false),
        (WalkOptions { latest_only: true, marker: "a".to_string(), ..Default::default() }, false, false),
        (WalkOptions::default(), true, false),
        (WalkOptions::default(), false, true),
    ];
    for (options, drop_reader, cancel) in runs {
        let ctx = Ctx::background();
        if cancel {
            ctx.cancel();
        }
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        let walking = tokio::spawn({
            let (objects, ctx) = (objects.clone(), ctx.clone());
            async move { objects.walk(&ctx, BucketPrefix::new(BUCKET, ""), sender, options).await }
        });
        if drop_reader {
            let _ = receiver.recv().await;
            drop(receiver);
        } else {
            while receiver.recv().await.is_some() {}
        }
        let _ = walking.await;
    }
}

pub async fn healing(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let _ = objects.heal_object(&ctx, ObjectRef::new(BUCKET, "a"), "", admin_types::HealOpts::default()).await;
    let _ = objects.heal_object(&ctx, ObjectRef::new(BUCKET, "a"), V1, admin_types::HealOpts { remove: true, ..Default::default() }).await;
    let _ = objects.heal_bucket(&ctx, BUCKET, admin_types::HealOpts::default()).await;
}

pub async fn buckets(cluster: &Cluster) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let _ = objects.make_bucket(&ctx, "other", MakeBucketOptions::default()).await;
    let _ = objects.delete_bucket(&ctx, "other", DeleteBucketOptions::default()).await;
}

macro_rules! sweep {
    ($name:ident, $scenario:ident) => {
        #[tokio::test(flavor = "multi_thread")]
        async fn $name() {
            let cluster = Cluster::start(stringify!($name), 2).await;
            let mut runs = 0;
            for op in OPS {
                runs += cluster.faults.sweep_calls(op, || set_up(&cluster), || $scenario(&cluster)).await.len();
            }
            assert!(runs > 10, "{runs} failing calls were swept");
            eprintln!("{}: {runs} failing drive calls swept", stringify!($name));
        }
    };
}

sweep!(writes_survive_a_failing_drive_call_each, writes);
sweep!(reads_survive_a_failing_drive_call_each, reads);
sweep!(data_reads_survive_a_failing_drive_call_each, data_reads);
sweep!(tagging_survives_a_failing_drive_call_each, tagging);
sweep!(bulk_deletes_survive_a_failing_drive_call_each, bulk_deletes);
sweep!(deletes_survive_a_failing_drive_call_each, deletes);
sweep!(listings_survive_a_failing_drive_call_each, listings);
sweep!(uploads_survive_a_failing_drive_call_each, uploads);
sweep!(completed_uploads_survive_a_failing_drive_call_each, completed_uploads);
sweep!(tier_history_survives_a_failing_drive_call_each, tier_history);
sweep!(metadata_copies_survive_a_failing_drive_call_each, metadata_copies);
sweep!(inputs_survive_a_failing_drive_call_each, inputs);
sweep!(walks_survive_a_failing_drive_call_each, walks);
sweep!(healing_survives_a_failing_drive_call_each, healing);
sweep!(buckets_survive_a_failing_drive_call_each, buckets);

#[tokio::test(flavor = "multi_thread")]
async fn the_listing_of_buckets_can_come_from_the_cache() {
    let cluster = Cluster::start("cached-buckets", 2).await;
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let cached = BucketOptions { cached: true, ..Default::default() };
    let listed = objects.list_buckets(&ctx, cached.clone()).await.expect("the first listing fills the cache");
    assert!(listed.iter().any(|bucket| bucket.name == BUCKET));
    let again = objects.list_buckets(&ctx, cached).await.expect("the cache answers");
    assert!(again.iter().any(|bucket| bucket.name == BUCKET));
    let bare = BucketOptions { no_metadata: true, ..Default::default() };
    assert!(!objects.list_buckets(&ctx, bare).await.expect("without the creation times").is_empty());
}
