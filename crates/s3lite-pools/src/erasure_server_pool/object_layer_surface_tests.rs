//! The object-layer surface of a node whose drives are all in memory: the calls the rest of the server makes
//! through `dyn ObjectLayer` and the answer the pools node gives for each of them — the buckets and the three
//! listings of a bucket, one name written, read, copied, tagged and deleted, the parts of a multipart upload,
//! and the administration of the node: its health, its storage, its drives, its healing and its shutdown.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_errkit::find as find_err;
use s3lite_ports::ports::object::{ObjectLayer, ReadRequest};
use s3lite_types::{
    cmd::{CompletePart, InvalidUploadID},
    reloc::api_shapes::MAX_PARTS_LIST,
};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncReadExt;

/// A bucket a test makes through the surface and removes again.
const MADE_BUCKET: &str = "surface";
/// The name the surface writes, lists, copies, tags and deletes.
const SURFACE_OBJECT: &str = "archive/note.txt";
/// The name a server-side copy of that name leaves behind.
const COPIED_OBJECT: &str = "archive/copy.txt";
/// The name a multipart upload assembles part by part.
const UPLOAD_OBJECT: &str = "archive/big.bin";
/// A completion applies the S3 part rule: every part but the last is at least 5 MiB.
const FIRST_PART_LEN: usize = 5 * 1024 * 1024;
const FIRST_PART: &[u8] = b"the first part of a large object";
const SECOND_PART: &[u8] = b"and its second part";
/// A parts listing that asks for every part one upload can hold; a zero here means "list nothing".
const ALL_PARTS: PartsPage = PartsPage { part_number_marker: 0, max_parts: MAX_PARTS_LIST as i32 };
/// A well-formed upload ID of the form the server issues, which no pool was ever asked to start.
const UNKNOWN_UPLOAD: &str = "MGYwZTBkMGMtMGIwYS00OTA4LTg3MDYtMDUwNDAzMDIwMTAweDE3MDAwMDAwMDAwMDAwMDAwMDA";

/// The node held the way the S3 layer and the administration hold it: only through the object-layer trait.
fn surface(pools: &Arc<ErasureServerPools>) -> Arc<dyn ObjectLayer> {
    pools.clone()
}

/// The bytes of a part large enough that a completion accepts it as a non-final part.
fn first_part() -> Vec<u8> {
    (0..FIRST_PART_LEN).map(|index| (index % 251) as u8).collect()
}

/// The names of a walk that answered no error; an item answered with an error fails the test.
fn walked_names(items: &[ItemOrErr<ObjectInfo>]) -> Vec<String> {
    items
        .iter()
        .map(|item| {
            assert!(item.err.is_none(), "the walk answered an error: {}", item.err.as_ref().unwrap());
            item.item.name.clone()
        })
        .collect()
}

/// The source of a copy the way the S3 layer hands it: the metadata of the source version plus the
/// reader over its content, which a copy that cannot update in place writes again.
fn copy_source(info: &ObjectInfo, bytes: &[u8]) -> ObjectInfo {
    let mut info = info.clone();
    info.put_obj_reader = Some(Arc::new(body_of(bytes)));
    info
}

/// The healing of one version, recording the name it was handed.
fn healing(record: Arc<Mutex<Vec<String>>>) -> HealObjectFn {
    Arc::new(move |bucket: String, name: String, _: String, _: admin_types::HealScanMode| {
        let record = record.clone();
        Box::pin(async move {
            record.lock().unwrap().push(format!("{bucket}/{name}"));
            Ok(())
        })
    })
}

/// The POST of a client who wants a version back for `days` and no longer than `expiry`.
fn post(days: i32, expiry: s3lite_time::Timestamp) -> ObjectOptions {
    ObjectOptions {
        transition: TransitionOptions {
            restore_request: Some(Arc::new(RestoreObjectRequest { days, ..Default::default() })),
            restore_expiry: expiry,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_answers_for_the_buckets_of_the_node_and_the_names_they_hold() {
    let (pools, _) = writable_pools(1, 4);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    let listed = layer.list_buckets(&ctx, BucketOptions::default()).await.unwrap();
    assert_eq!(listed.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(), [WRITABLE_BUCKET], "the surface lists the bucket the drives hold");

    layer.make_bucket(&ctx, MADE_BUCKET, MakeBucketOptions::default()).await.unwrap();
    let made = layer.get_bucket_info(&ctx, MADE_BUCKET, BucketOptions::default()).await.unwrap();
    assert_eq!(made.name, MADE_BUCKET, "a bucket made through the surface is the bucket the node answers for");

    let written = ObjectLayer::put_object(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), body_of(WRITABLE_BYTES), ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!((written.bucket.as_str(), written.name.as_str()), (WRITABLE_BUCKET, SURFACE_OBJECT));

    let page = layer
        .list_objects(&ctx, ListObjectsArgs { bucket: WRITABLE_BUCKET, prefix: "archive/", marker: "", delimiter: "", max_keys: 100 })
        .await
        .unwrap();
    assert_eq!(page.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), [SURFACE_OBJECT], "the v1 listing answers the name the surface wrote");

    let page = layer
        .list_objects_v2(
            &ctx,
            ListObjectsV2Args { bucket: WRITABLE_BUCKET, prefix: "", continuation_token: "", delimiter: "", max_keys: 100, fetch_owner: false, start_after: "" },
        )
        .await
        .unwrap();
    assert_eq!(page.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), [SURFACE_OBJECT], "the v2 listing answers the same name");
    assert!(page.prefixes.is_empty(), "without a delimiter nothing is grouped");

    let page = layer
        .list_objects_v2(
            &ctx,
            ListObjectsV2Args { bucket: WRITABLE_BUCKET, prefix: "", continuation_token: "", delimiter: "/", max_keys: 100, fetch_owner: false, start_after: "" },
        )
        .await
        .unwrap();
    assert!(page.objects.is_empty(), "a delimiter moves the name under its prefix instead of answering it");
    assert_eq!(page.prefixes, ["archive/".to_string()], "the delimiter groups the key of that name under one prefix");

    let page = layer
        .list_object_versions(&ctx, ListVersionsArgs { bucket: WRITABLE_BUCKET, prefix: "archive/", marker: "", version_marker: "", delimiter: "", max_keys: 100 })
        .await
        .unwrap();
    assert_eq!(page.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), [SURFACE_OBJECT], "the versions listing answers the one version of that name");

    let (out, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(100);
    layer.walk(&ctx, BucketPrefix::new(WRITABLE_BUCKET, "archive/"), out, WalkOptions::default()).await.expect("the walk of one prefix ends well");
    let items = tokio::time::timeout(std::time::Duration::from_secs(20), async move {
        let mut items = Vec::new();
        while let Some(item) = received.recv().await {
            items.push(item);
        }
        items
    })
    .await
    .expect("a walk closes the results of its caller once it ends");
    assert_eq!(walked_names(&items), [SURFACE_OBJECT], "the walk streams the name under the prefix it was given");

    layer.delete_bucket(&ctx, MADE_BUCKET, DeleteBucketOptions::default()).await.unwrap();
    let gone = layer.get_bucket_info(&ctx, MADE_BUCKET, BucketOptions::default()).await.unwrap_err();
    assert!(is_err_bucket_not_found(&gone), "the bucket the surface made is gone once the surface removes it: {gone:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_writes_reads_copies_tags_and_deletes_one_name() {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    let written = ObjectLayer::put_object(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), body_of(WRITABLE_BYTES), ObjectOptions::default())
        .await
        .unwrap();
    let info = layer.get_object_info(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!((info.size, info.e_tag.as_str()), (WRITABLE_BYTES.len() as i64, written.e_tag.as_str()), "the info the surface answers is the write it made");

    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = ObjectLayer::get_object_n_info(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), request, ObjectOptions::default())
        .await
        .unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    assert_eq!(bytes, WRITABLE_BYTES, "the surface reads back the bytes it wrote");

    let spec = |dst: &'static str| CopySpec {
        src_bucket: WRITABLE_BUCKET,
        src_object: SURFACE_OBJECT,
        dst_bucket: WRITABLE_BUCKET,
        dst_object: dst,
        src_info: copy_source(&info, WRITABLE_BYTES),
        src_opts: ObjectOptions::default(),
        dst_opts: ObjectOptions::default(),
    };
    let plan = layer.prepare_copy_object(&ctx, spec(COPIED_OBJECT)).await.unwrap();
    assert!((plan.pool_idx as usize) < pools.server_pools.len(), "the plan names one of the pools of the node: {}", plan.pool_idx);

    let copied = layer.copy_object(&ctx, spec(COPIED_OBJECT)).await.unwrap();
    assert_eq!(copied.name, COPIED_OBJECT, "the copy answers the name it made");

    let tagged = layer.put_object_tags(&ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), "env=prod", ObjectOptions::default()).await.unwrap();
    assert_eq!(tagged.user_tags.as_str(), "env=prod", "the tags a caller set are the tags the write answers");
    let tags = layer.get_object_tags(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(tags.map(|tags| tags.string()), Some("env=prod".to_string()), "the surface reads the tags back");

    let metadata = layer
        .put_object_metadata(
            &ctx,
            WRITABLE_BUCKET,
            SURFACE_OBJECT,
            ObjectOptions {
                m_time: s3lite_time::Timestamp::from_secs_nanos(1_700_000_500, 0),
                eval_metadata_fn: Some(eval_metadata_fn_sync(|info: &mut ObjectInfo, _: Option<Error>| {
                    info.user_defined.insert("owner".to_string(), "team-a".to_string());
                    (ReplicateDecision::default(), None)
                })),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(metadata.user_defined.get("owner").map(String::as_str), Some("team-a"), "the callback of the caller wrote the metadata it was handed");
    let kept = layer.get_object_info(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(kept.user_defined.get("owner").map(String::as_str), Some("team-a"), "the pool that holds the copy kept the new metadata for the next read");

    let untagged = layer.delete_object_tags(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(untagged.user_tags, "", "the tags of the name are gone once the surface deletes them");

    let deleted = ObjectLayer::delete_object(&layer, &ctx, WRITABLE_BUCKET, COPIED_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(deleted.name, COPIED_OBJECT, "the delete answers the name it removed");
    let missing = layer.get_object_info(&ctx, WRITABLE_BUCKET, COPIED_OBJECT, ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&missing), "the copied name is gone from every drive: {missing:#}");

    let (deleted, errs) = layer
        .delete_objects(
            &ctx,
            WRITABLE_BUCKET,
            vec![ObjectToDelete { object_v: ObjectV { object_name: SURFACE_OBJECT.to_string(), version_id: String::new() }, ..Default::default() }],
            ObjectOptions::default(),
        )
        .await;
    assert!(errs.iter().all(Option::is_none), "the bulk delete answered no error: {errs:?}");
    assert_eq!(deleted.iter().map(|object| object.object_name.as_str()).collect::<Vec<_>>(), [SURFACE_OBJECT]);

    let gone = ObjectInfo { version_id: NULL_VERSION_ID.to_string(), ..Default::default() };
    let asked = layer.restore_request(&ctx, ObjectRef::new(WRITABLE_BUCKET, "a-name-nothing-wrote"), post(1, s3lite_time::Timestamp::from_secs_nanos(1_800_000_000, 0)), gone).await;
    match asked {
        Err(refused) => assert!(is_err_version_not_found(&refused), "a POST restore of a name no pool holds answers the absence of the version: {refused:#}"),
        Ok(_) => panic!("a POST restore of a name no pool holds must not answer a status"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_runs_a_multipart_upload_from_its_start_to_its_completion() {
    let (pools, _) = writable_pools(1, 4);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    let started = layer.new_multipart_upload(&ctx, WRITABLE_BUCKET, UPLOAD_OBJECT, ObjectOptions::default()).await.unwrap();
    assert!(!started.upload_id.is_empty(), "an initiated upload answers with an id");
    let upload = UploadRef::new(WRITABLE_BUCKET, UPLOAD_OBJECT, &started.upload_id);

    let uploads = layer
        .list_multipart_uploads(&ctx, ListUploadsArgs { bucket: WRITABLE_BUCKET, prefix: "", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 100 })
        .await
        .unwrap();
    assert_eq!(uploads.uploads.iter().map(|upload| upload.upload_id.as_str()).collect::<Vec<_>>(), [started.upload_id.as_str()], "the open upload is listed by the bucket it belongs to");

    let first = first_part();
    let part1 = layer.put_object_part(&ctx, PartRef { upload, part_id: 1 }, body_of(&first), ObjectOptions::default()).await.unwrap();
    assert_eq!((part1.part_number, part1.size), (1, first.len() as i64));

    let source = ObjectLayer::put_object(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, COPIED_OBJECT), body_of(SECOND_PART), ObjectOptions::default()).await.unwrap();
    let part2 = layer
        .copy_object_part(
            &ctx,
            CopyPartSpec {
                copy: CopySpec {
                    src_bucket: WRITABLE_BUCKET,
                    src_object: COPIED_OBJECT,
                    dst_bucket: WRITABLE_BUCKET,
                    dst_object: UPLOAD_OBJECT,
                    src_info: copy_source(&source, SECOND_PART),
                    src_opts: ObjectOptions::default(),
                    dst_opts: ObjectOptions::default(),
                },
                upload_id: &started.upload_id,
                part_id: 2,
                start_offset: 0,
                length: SECOND_PART.len() as i64,
            },
        )
        .await
        .unwrap();
    assert_eq!((part2.part_number, part2.size), (2, SECOND_PART.len() as i64), "a part copied out of another name lands with the length of the range");

    let info = layer.get_multipart_info(&ctx, upload, ObjectOptions::default()).await.unwrap();
    assert_eq!((info.bucket.as_str(), info.object.as_str()), (WRITABLE_BUCKET, UPLOAD_OBJECT), "the upload answers the name it was started for");

    let parts = layer.list_object_parts(&ctx, upload, ALL_PARTS, ObjectOptions::default()).await.unwrap();
    assert_eq!(parts.parts.iter().map(|part| part.part_number).collect::<Vec<_>>(), [1, 2], "both parts of the upload are listed");

    let completed = layer
        .complete_multipart_upload(
            &ctx,
            upload,
            vec![
                CompletePart { part_number: 1, e_tag: part1.e_tag, size: part1.size, ..Default::default() },
                CompletePart { part_number: 2, e_tag: part2.e_tag, size: part2.size, ..Default::default() },
            ],
            ObjectOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(completed.size, (first.len() + SECOND_PART.len()) as i64, "the completed object is as large as all its parts");

    let second = layer.new_multipart_upload(&ctx, WRITABLE_BUCKET, UPLOAD_OBJECT, ObjectOptions::default()).await.unwrap();
    let second_upload = UploadRef::new(WRITABLE_BUCKET, UPLOAD_OBJECT, &second.upload_id);
    layer.put_object_part(&ctx, PartRef { upload: second_upload, part_id: 1 }, body_of(FIRST_PART), ObjectOptions::default()).await.unwrap();
    layer.abort_multipart_upload(&ctx, second_upload, ObjectOptions::default()).await.unwrap();
    let uploads = layer
        .list_multipart_uploads(&ctx, ListUploadsArgs { bucket: WRITABLE_BUCKET, prefix: "", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 100 })
        .await
        .unwrap();
    assert!(uploads.uploads.iter().all(|upload| upload.upload_id != second.upload_id), "an aborted upload is no longer open");

    let unknown = UploadRef::new(WRITABLE_BUCKET, UPLOAD_OBJECT, UNKNOWN_UPLOAD);
    let refused = layer.get_multipart_info(&ctx, unknown, ObjectOptions::default()).await.unwrap_err();
    assert!(find_err::<_, InvalidUploadID>(&refused).is_some(), "an upload id no pool holds is refused: {refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_answers_the_health_the_storage_and_the_drives_of_the_node() {
    let (pools, _) = formatted_writable_pools(2, 4);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    assert!(layer.as_any().downcast_ref::<ErasureServerPools>().is_some(), "the surface hands back the node it wraps");
    assert!(!layer.legacy(), "a node of the v3 distribution algorithm is not a legacy deployment");

    let backend = layer.backend_info();
    assert_eq!(backend.type_, admin_types::ERASURE, "the object layer of a node of pools is an erasure backend");
    assert_eq!(backend.drives_per_set, [4, 4], "both pools of the node hold one set of four drives");
    assert_eq!(backend.total_sets, [1, 1]);
    assert_eq!(backend.standard_sc_parity, 2, "a set of four drives keeps two of them for parity");
    assert_eq!(backend.standard_sc_data, [2, 2], "the same set writes two data blocks");

    assert_eq!(layer.set_drive_counts(), [4, 4], "the stripe size of each pool in order");
    let disks = layer.get_disks(0, 0).unwrap();
    assert_eq!(disks.len(), 4, "the surface hands the drives of the first set of the first pool");
    match layer.get_disks(0, 1) {
        Err(missing) => assert!(format!("{missing}").contains("not found"), "a set the node does not have is refused: {missing}"),
        Ok(disks) => panic!("the second set of a pool with one set must not answer {} drives", disks.len()),
    }

    let local = layer.local_storage_info(&ctx, false).await;
    assert_eq!(local.disks.len(), 8, "the node reports every drive it holds");
    assert_eq!(local.backend.drives_per_set, [4, 4]);
    let cluster = layer.storage_info(&ctx, false).await;
    assert_eq!(cluster.disks.len(), local.disks.len(), "a node with no peers answers its own drives");

    let health = layer.health(&ctx, HealthOptions::default()).await;
    assert!(health.healthy && health.healthy_read, "a node whose every set holds a full quorum is healthy");
    assert_eq!(health.es_health.len(), 2, "the health of each of the two sets is answered");

    layer.shutdown(&ctx).await.expect("the shutdown of the node ends well");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_runs_the_healing_and_the_tier_of_the_node() {
    let (pools, _) = formatted_writable_pools(1, 4);
    install_tier_services(&pools);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    let written = ObjectLayer::put_object(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), body_of(WRITABLE_BYTES), ObjectOptions::default())
        .await
        .unwrap();

    let format = layer.heal_format(&ctx, false).await;
    match format {
        Ok(item) => assert_eq!(item.detail, "disk-format", "the heal of the format answers the format it looked at"),
        Err(error) => assert!(find_err::<_, ErasureError>(&error).is_some(), "the drives already carry the format of the node: {error:#}"),
    }

    let bucket = layer.heal_bucket(&ctx, WRITABLE_BUCKET, admin_types::HealOpts::default()).await.unwrap();
    assert_eq!(bucket.bucket, WRITABLE_BUCKET, "the heal of a bucket answers the bucket it healed");

    let (item, error) = layer.heal_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), "", admin_types::HealOpts::default()).await;
    assert_eq!(item.object, SURFACE_OBJECT, "the heal of one name answers that name");
    assert!(error.is_none(), "a name every drive of its set holds needs no healing: {}", error.map(|error| format!("{error:#}")).unwrap_or_default());

    let record = Arc::new(Mutex::new(Vec::new()));
    layer
        .heal_objects(&ctx, BucketPrefix::new(WRITABLE_BUCKET, ""), admin_types::HealOpts { recursive: true, ..Default::default() }, healing(record.clone()))
        .await
        .expect("the heal of the whole bucket ends well");
    assert_eq!(record.lock().unwrap().as_slice(), [format!("{WRITABLE_BUCKET}/{SURFACE_OBJECT}")], "the healer of the administration is handed the one name of the bucket");

    layer
        .check_abandoned_parts(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, admin_types::HealOpts { remove: true, ..Default::default() })
        .await
        .expect("the removal of abandoned parts of a name ends well");

    layer
        .transition_object(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, transition_options(&written, TIER_NAME))
        .await
        .expect("the version moves to the tier of the node");

    let refused = layer
        .restore_transitioned_object(&ctx, WRITABLE_BUCKET, "a-name-nothing-wrote", ObjectOptions { transition: TransitionOptions { restore_expiry: s3lite_time::Timestamp::from_secs_nanos(1_800_000_000, 0), ..Default::default() }, version_id: NULL_VERSION_ID.to_string(), ..Default::default() })
        .await
        .unwrap_err();
    assert!(is_err_version_not_found(&refused), "a restore of a name no pool holds answers the absence of the version: {refused:#}");

    let refused = layer
        .decom_tiered_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), FileInfo::default(), ObjectOptions { data_movement: true, src_pool_idx: 0, ..Default::default() })
        .await
        .unwrap_err();
    assert!(format!("{refused}").contains("decommissioning"), "a node with one pool has nowhere to move a tiered version to: {refused}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_namespace_scan_of_a_node_that_holds_no_bucket_answers_one_empty_update() {
    let (pools, _) = writable_pools(1, 4);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    layer.delete_bucket(&ctx, WRITABLE_BUCKET, DeleteBucketOptions::default()).await.expect("the bucket of the node is removed");
    assert!(layer.list_buckets(&ctx, BucketOptions::default()).await.unwrap().is_empty(), "the node holds no bucket any more");

    let (updates, mut received) = tokio::sync::mpsc::channel::<DataUsageInfo>(8);
    layer.ns_scanner(&ctx, updates, 0, admin_types::HEAL_NORMAL_SCAN).await.expect("the scan of a node without buckets ends well");
    let update = received.recv().await.expect("a node without buckets still answers one update of the usage");
    assert_eq!(update.objects_total_count, 0, "the empty node scanned no object");
    let closed = tokio::time::timeout(std::time::Duration::from_secs(5), received.recv()).await.expect("the scan closes the channel of its updates");
    assert!(closed.is_none(), "no update follows the one the empty node answered");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_the_format_of_a_node_whose_format_lock_is_held_for_longer_than_it_waits_gives_up() {
    let (pools, _) = writable_pools(1, 4);
    let held = pools.new_ns_lock(pools.sys().meta(), &[FORMAT_CONFIG_FILE]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the format yet");
    pools.deps.operation_timeout.timeout.store(std::time::Duration::from_millis(100).as_nanos() as i64, std::sync::atomic::Ordering::SeqCst);

    let error = pools.heal_format(&Ctx::background(), false).await.expect_err("another healer holds the format");
    held.unlock_exclusive(holder);

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
}
