//! The set topology of a pool: how a drive that was lost is connected again and put back at its place (or refused), what
//! is reported about the drives that cannot be connected, the list of deleted buckets of the drives, and the operations
//! of the sets over objects (copy between sets, uploads, bulk and prefix deletes).
use super::fixture::{PoolShape, TestServer, put_reader};
use anyhow::anyhow;
use s3lite_config::internal::config::drive;
use s3lite_crypto::internal::crypto::Type;
use s3lite_erasure::cmd::ReadAt;
use s3lite_erasure::env::EngineHost;
use s3lite_heal::heal_ports::HealSlots;
use s3lite_kernel::domain::kernel::objnames::DELETED_BUCKETS_PREFIX;
use s3lite_metacache::host::MetacacheHost;
use s3lite_pools::{
    ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart8, ErasureSets,
    HealingTrackerPersist, formats_to_drives_info,
};
use s3lite_ports::cmd::healing_tracker::init_healing_tracker;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{CopySpec, ListUploadsArgs, ObjectLayer, ObjectRef, ReadRequest, UploadRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::set;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectDeleter, ObjectIO, cfg, document};
use s3lite_service_core::cmd::hub_ports::{ServerOptions, TierConfigEditing};
use s3lite_service_core::cmd::pools_types::list_deleted_buckets;
use s3lite_sysio::disk;
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo, VolInfo, endpoint};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::admin_types;
use s3lite_ctx::Ctx;
use std::path::PathBuf;

const BUCKET: &str = "sets-bucket";
const V1: &str = "11111111-1111-4111-8111-111111111111";
const V2: &str = "22222222-2222-4222-8222-222222222222";

fn sets_of(server: &TestServer, pool: usize) -> Arc<ErasureSets> {
    server.pools().server_pools[pool].clone()
}

fn meta_dir(server: &TestServer) -> String {
    server.app.cells.rt.sys_dirs().meta().to_string()
}

fn format_file(server: &TestServer, drive: usize) -> PathBuf {
    server.drive(0, 0, drive).join(meta_dir(server)).join("format.json")
}

fn slot(sets: &ErasureSets, set: usize, drive: usize) -> Option<Arc<dyn StorageAPI>> {
    sets.erasure_disks.read()[set][drive].clone()
}

fn empty_slot(sets: &ErasureSets, set: usize, drive: usize) {
    sets.erasure_disks.write()[set][drive] = None;
}

fn queued_for_heal(sets: &ErasureSets, endpoint: &Endpoint) -> bool {
    sets.deps.heal.background_heal_state().get_heal_local_disk_endpoints().iter().any(|queued| queued.string() == endpoint.string())
}

/// What was printed about the endpoint: the errors and how many times each was counted.
fn printed(sets: &ErasureSets, endpoint: &Endpoint) -> Option<HashMap<String, i64>> {
    sets.deps.host.options.endpoint_errors().lock().get(&endpoint.string()).cloned()
}

/// `names` of the objects that hash to the set.
fn names_in_set(sets: &ErasureSets, set: i32, count: usize) -> Vec<String> {
    (0..10_000).map(|number| format!("object-{number}")).filter(|name| sets.get_hashed_set_index(name) == set).take(count).collect()
}

// ----------------------------------------------------------------------------- connecting the drives of a set

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_is_missing_from_its_slot_is_connected_again_at_its_place_in_the_set() {
    let server = TestServer::start("sets-reconnect").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[2].clone();
    empty_slot(&sets, 0, 2);

    sets.connect_disks(true).await;

    let disk = slot(&sets, 0, 2).expect("the drive is back in its slot");
    assert_eq!(disk.endpoint().string(), endpoint.string());
    assert_eq!(disk.get_disk_id().expect("the id of the drive"), sets.format.erasure.sets[0][2], "the drive has the id of its place in the format");
    assert!(sets.last_connect_disks_op_time.lock().is_some(), "the time of the connect run is kept");
    assert!(sets.deps.drives.contains(&endpoint.string()), "a local drive is registered");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_comes_back_with_an_unfinished_healing_is_queued_for_the_heal() {
    let server = TestServer::start("sets-reconnect-healing").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[1].clone();
    let disk = slot(&sets, 0, 1).expect("a drive");
    let mut tracker = init_healing_tracker(disk, "heal-id-reconnect", sets.sys());
    tracker.save(server.app, &Ctx::background()).await.expect("the tracker of the healing");
    empty_slot(&sets, 0, 1);

    sets.connect_disks(false).await;

    assert!(slot(&sets, 0, 1).is_some(), "the drive is in its slot again");
    assert!(queued_for_heal(&sets, &endpoint), "its healing is not finished");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_drive_without_a_format_is_queued_for_the_heal_and_not_reported() {
    let server = TestServer::start("sets-reconnect-unformatted").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[1].clone();
    std::fs::remove_file(format_file(&server, 1)).expect("the format of the drive");
    empty_slot(&sets, 0, 1);

    sets.connect_disks(true).await;

    assert!(queued_for_heal(&sets, &endpoint), "an unformatted drive is healed");
    assert!(slot(&sets, 0, 1).is_none(), "it is not put into the set before the heal");
    assert!(printed(&sets, &endpoint).is_none(), "a drive that is only unformatted is not an error to print");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_whose_format_cannot_be_read_is_reported_once_and_only_when_the_run_is_asked_to_report() {
    let server = TestServer::start("sets-reconnect-damaged").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[3].clone();
    std::fs::write(format_file(&server, 3), b"this is not a format").expect("a damaged format");
    empty_slot(&sets, 0, 3);

    sets.connect_disks(false).await;
    assert!(printed(&sets, &endpoint).is_none(), "a quiet run reports nothing");

    sets.connect_disks(true).await;
    let errors = printed(&sets, &endpoint).expect("the failure is reported");
    assert_eq!(errors.values().copied().collect::<Vec<_>>(), vec![1], "{errors:?}");
    sets.connect_disks(true).await;
    assert_eq!(printed(&sets, &endpoint).expect("reported").values().copied().collect::<Vec<_>>(), vec![1], "the same failure is not reported again");
    assert!(slot(&sets, 0, 3).is_none());
    assert!(!queued_for_heal(&sets, &endpoint), "a damaged format is not a drive to heal");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_is_refused_when_the_slot_of_its_place_holds_another_drive() {
    let server = TestServer::start("sets-reconnect-ordering").await;
    let sets = sets_of(&server, 0);
    let (lost, holder) = (sets.endpoints.endpoints[1].clone(), sets.endpoints.endpoints[2].clone());
    let holder_disk = slot(&sets, 0, 2);
    sets.erasure_disks.write()[0][1] = holder_disk;

    sets.connect_disks(true).await;

    assert_eq!(slot(&sets, 0, 1).expect("the slot is not emptied").endpoint().string(), holder.string(), "the drive that holds the place stays");
    let errors = printed(&sets, &lost).expect("the refusal is reported");
    assert!(errors.keys().any(|error| error.contains("unexpected drive ordering")), "{errors:?}");
}

/// Rewrites the format file of the drive so that it names `to` where it named `from`: its own place, and its place in the sets.
fn rename_drive_in_format(server: &TestServer, drive: usize, from: &str, to: &str) {
    let path = format_file(server, drive);
    let text = std::fs::read_to_string(&path).expect("the format");
    assert!(text.contains(from), "the format names the drive");
    std::fs::write(&path, text.replace(from, to)).expect("the format is written");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_belongs_to_another_deployment_is_refused_and_reported() {
    let server = TestServer::start("sets-reconnect-foreign").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[0].clone();
    rename_drive_in_format(&server, 0, &sets.format.erasure.sets[0][0], "00000000-0000-4000-8000-000000000000");
    empty_slot(&sets, 0, 0);

    sets.connect_disks(true).await;

    assert!(slot(&sets, 0, 0).is_none(), "a drive of another deployment is not used");
    let errors = printed(&sets, &endpoint).expect("the refusal is reported");
    assert!(errors.keys().any(|error| error.contains("do not match")), "{errors:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_whose_format_does_not_name_its_own_place_is_not_opened_and_is_reported_once() {
    let server = TestServer::start("sets-reconnect-nameless").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[0].clone();
    let own = sets.format.erasure.sets[0][0].clone();
    let path = format_file(&server, 0);
    let document: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).expect("the format")).expect("a json format");
    let nobody = "00000000-0000-4000-8000-000000000000";
    let text = serde_json::to_string(&document).expect("json").replacen(&format!("\"this\":\"{own}\""), &format!("\"this\":\"{nobody}\""), 1);
    assert!(text.contains(nobody), "the format of the drive was changed");
    std::fs::write(&path, text).expect("the format is written");
    empty_slot(&sets, 0, 0);

    sets.connect_disks(true).await;

    assert!(slot(&sets, 0, 0).is_none());
    let errors = printed(&sets, &endpoint).expect("the failure is reported");
    assert!(errors.keys().any(|error| error.contains("not found")), "{errors:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_monitor_connects_a_lost_drive_again_and_stops_when_its_context_ends() {
    let server = TestServer::start("sets-monitor").await;
    let sets = sets_of(&server, 0);
    let ctx = Ctx::background();
    let monitor = tokio::spawn(sets.clone().monitor_and_connect_endpoints(ctx.clone(), Duration::from_millis(100)));
    empty_slot(&sets, 0, 3);

    let started = std::time::Instant::now();
    while slot(&sets, 0, 3).is_none() {
        assert!(started.elapsed() < Duration::from_secs(20), "the drive was not connected again");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await; // some more rounds of the interval
    ctx.cancel();

    tokio::time::timeout(Duration::from_secs(5), monitor).await.expect("the monitor stops with its context").expect("no panic");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_state_of_each_drive_follows_its_format_and_the_reason_it_has_none() {
    let server = TestServer::start("sets-drive-info").await;
    let sets = sets_of(&server, 0);
    let mut own = sets.format.clone();
    own.erasure.this = sets.format.erasure.sets[0][0].clone();
    let formats = vec![Some(own), None, None, None];
    let errors: Vec<Option<Error>> = vec![None, Some(StorageError::UnformattedDisk.into()), Some(StorageError::DiskNotFound.into()), Some(anyhow!("a broken drive"))];

    let info = formats_to_drives_info(&sets.endpoints.endpoints, &formats, &errors);

    let states: Vec<&str> = info.iter().map(|drive| drive.state.as_str()).collect();
    assert_eq!(states, vec![admin_types::DRIVE_STATE_OK, admin_types::DRIVE_STATE_MISSING, admin_types::DRIVE_STATE_OFFLINE, admin_types::DRIVE_STATE_CORRUPT]);
    assert_eq!(info[0].uuid, sets.format.erasure.sets[0][0]);
    assert!(info[1..].iter().all(|drive| drive.uuid.is_empty()));
    for (index, drive) in info.iter().enumerate() {
        assert_eq!(drive.endpoint, sets.endpoints.endpoints[index].string());
    }
}

// ----------------------------------------------------------------------------- the list of deleted buckets

#[tokio::test(flavor = "multi_thread")]
async fn the_deleted_buckets_of_all_drives_are_listed_while_a_quorum_of_the_drives_answers() {
    let server = TestServer::start("sets-deleted-buckets").await;
    let sets = sets_of(&server, 0);
    let meta = meta_dir(&server);
    for (drive, bucket) in [(0, "gone-a"), (1, "gone-a"), (2, "gone-b"), (3, "gone-b")] {
        std::fs::create_dir_all(server.drive(0, 0, drive).join(&meta).join(BUCKET_META_PREFIX).join(DELETED_BUCKETS_PREFIX).join(bucket)).expect("a deleted bucket");
    }
    // an entry that cannot be looked at (a link to nowhere) is left out
    #[cfg(unix)]
    std::os::unix::fs::symlink("/nowhere/at/all", server.drive(0, 0, 0).join(&meta).join(BUCKET_META_PREFIX).join(DELETED_BUCKETS_PREFIX).join("dangling")).expect("a dangling link");
    let ctx = Ctx::background();
    let names = |found: &dashmap::DashMap<String, VolInfo>| {
        let mut names: Vec<String> = found.iter().map(|entry| entry.value().name.clone()).collect();
        names.sort();
        names
    };
    let mut disks = sets.get_disks(0)();

    let found = dashmap::DashMap::new();
    list_deleted_buckets(&ctx, &disks, &found, 2, sets.sys()).await.expect("the list");
    assert_eq!(names(&found), vec!["gone-a".to_string(), "gone-b".to_string()]);

    // a slot without a drive is left out
    disks[2] = None;
    disks[3] = None;
    let found = dashmap::DashMap::new();
    list_deleted_buckets(&ctx, &disks, &found, 2, sets.sys()).await.expect("the list of the drives that are there");
    assert_eq!(names(&found), vec!["gone-a".to_string()]);

    // a request that is canceled gets no list
    let canceled = Ctx::background();
    canceled.cancel();
    let found = dashmap::DashMap::new();
    let refused = list_deleted_buckets(&canceled, &sets.get_disks(0)(), &found, 2, sets.sys()).await.expect_err("a canceled request");
    assert!(s3lite_ctx::is_canceled(&refused), "{refused:#}");
}

// ----------------------------------------------------------------------------- operations over the sets

async fn two_set_pool(tag: &str, versioned: bool) -> (TestServer, Arc<ErasureSets>) {
    let server = TestServer::start_shaped(tag, &[PoolShape::new(2, 4)]).await;
    let options = MakeBucketOptions { versioning_enabled: versioned, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), BUCKET, options).await.expect("a bucket");
    let sets = sets_of(&server, 0);
    (server, sets)
}

fn versioned(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }
}

fn named_version_of(version_id: &str) -> ObjectOptions {
    ObjectOptions { version_id: version_id.to_string(), ..Default::default() }
}

async fn read_through_sets(sets: &ErasureSets, object: &str) -> Vec<u8> {
    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = ObjectIO::get_object_n_info(sets, &Ctx::background().to_token(), ObjectRef::new(BUCKET, object), request, ObjectOptions::default()).await.expect("the object");
    let mut content = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut reader.reader, &mut content).await.expect("the content");
    reader.close().expect("the reader is closed");
    content
}

fn copy_spec<'a>(source: &'a str, destination: &'a str, src_info: ObjectInfo, options: (ObjectOptions, ObjectOptions)) -> CopySpec<'a> {
    CopySpec { src_bucket: BUCKET, src_object: source, dst_bucket: BUCKET, dst_object: destination, src_info, src_opts: options.0, dst_opts: options.1 }
}

async fn stored_info(sets: &ErasureSets, object: &str) -> ObjectInfo {
    sets.get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.expect("the object info")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_between_two_sets_writes_the_content_and_the_metadata_of_the_source_into_the_set_of_the_destination() {
    let (server, sets) = two_set_pool("sets-copy-across", false).await;
    let (source, destination) = (names_in_set(&sets, 0, 1).remove(0), names_in_set(&sets, 1, 1).remove(0));
    server.put_object(BUCKET, &source, b"content of the source").await;
    let mut info = stored_info(&sets, &source).await;
    info.metadata_only = true;
    info.user_defined.insert("x-amz-meta-colour".to_string(), "blue".to_string());
    info.put_obj_reader = Some(Arc::new(put_reader(b"content of the source")));

    let copied = sets.copy_object(copy_spec(&source, &destination, info, Default::default())).await.expect("the copy");

    assert_eq!(copied.size, 21);
    assert_eq!(read_through_sets(&sets, &destination).await, b"content of the source");
    assert_eq!(stored_info(&sets, &destination).await.user_defined.get("x-amz-meta-colour").map(String::as_str), Some("blue"));
    assert_eq!(read_through_sets(&sets, &source).await, b"content of the source", "the source stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_whose_reader_is_shared_with_another_holder_still_writes_the_content() {
    let (server, sets) = two_set_pool("sets-copy-shared", false).await;
    let (source, destination) = (names_in_set(&sets, 0, 1).remove(0), names_in_set(&sets, 1, 1).remove(0));
    server.put_object(BUCKET, &source, b"shared reader content").await;
    let reader = Arc::new(put_reader(b"shared reader content"));
    let other_holder = reader.clone();
    let mut info = stored_info(&sets, &source).await;
    info.metadata_only = true;
    info.put_obj_reader = Some(reader);

    sets.copy_object(copy_spec(&source, &destination, info, Default::default())).await.expect("the copy");

    assert_eq!(read_through_sets(&sets, &destination).await, b"shared reader content");
    drop(other_holder);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_cannot_be_done_in_place_and_has_no_data_to_write_is_an_invalid_argument() {
    let (server, sets) = two_set_pool("sets-copy-no-data", false).await;
    let same_set = names_in_set(&sets, 0, 2);
    let other_set = names_in_set(&sets, 1, 1);
    server.put_object(BUCKET, &same_set[0], b"data").await;
    let stored = stored_info(&sets, &same_set[0]).await;
    let invalid = |error: Error| s3lite_errkit::has(&error, &RequestError::InvalidArgument);

    // another set
    let info = ObjectInfo { metadata_only: true, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &other_set[0], info, Default::default())).await.expect_err("no reader")));
    // the same set, but the copy rewrites the data
    let info = ObjectInfo { metadata_only: false, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[1], info, Default::default())).await.expect_err("no reader")));
    // the same set, an object that is stored in a legacy layout is not copied in place
    let info = ObjectInfo { metadata_only: true, legacy: true, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[0], info, Default::default())).await.expect_err("no reader")));
    // a versioned destination of an object that is stored in a legacy layout: not in place
    let info = ObjectInfo { metadata_only: true, legacy: true, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[0], info, (named_version_of(V1), versioned("")))).await.expect_err("no reader")));
    // a versioned destination from the version it is: there is no new version to make
    let info = ObjectInfo { metadata_only: true, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[0], info, (ObjectOptions::default(), versioned("")))).await.expect_err("no reader")));
    // the same set into an unversioned destination from a named version of the source: not in place either
    let info = ObjectInfo { metadata_only: true, ..stored };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[0], info, (named_version_of(V1), ObjectOptions::default()))).await.expect_err("no reader")));
}


#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_copy_inside_a_set_changes_the_addressed_version_or_adds_a_version_that_refers_to_the_content() {
    let (_server, sets) = two_set_pool("sets-copy-versions", true).await;
    let name = names_in_set(&sets, 0, 1).remove(0);
    let ctx = Ctx::background();
    sets.put_object(ObjectRef::new(BUCKET, &name), &mut put_reader(b"versioned content"), versioned(V1)).await.expect("a version");
    let source = sets.get_object_info(&ctx, BUCKET, &name, ObjectOptions { version_id: V1.to_string(), ..Default::default() }).await.expect("the version");

    // the version that is named for the source and the destination is changed where it is
    let mut changed = ObjectInfo { metadata_only: true, ..source.clone() };
    changed.user_defined.insert("x-amz-meta-colour".to_string(), "green".to_string());
    sets.copy_object(copy_spec(&name, &name, changed, (versioned(V1), versioned(V1)))).await.expect("the copy in place");
    let after = sets.get_object_info(&ctx, BUCKET, &name, ObjectOptions { version_id: V1.to_string(), ..Default::default() }).await.expect("the version");
    assert_eq!(after.user_defined.get("x-amz-meta-colour").map(String::as_str), Some("green"));

    // into a versioned destination without a version: a new version that refers to the content of the old one
    let referring = ObjectInfo { metadata_only: true, ..after };
    let copied = sets.copy_object(copy_spec(&name, &name, referring, (versioned(V1), ObjectOptions { versioned: true, ..Default::default() }))).await.expect("the copy by reference");
    assert_ne!(copied.version_id, V1);
    assert_eq!(stored_info(&sets, &name).await.version_id, copied.version_id, "the new version is the latest");
    assert_eq!(read_through_sets(&sets, &name).await, b"versioned content");

    // into a versioned destination with a version of its own: the new version has that id
    let named = ObjectInfo { metadata_only: true, ..stored_info(&sets, &name).await };
    let kept = sets.copy_object(copy_spec(&name, &name, named, (versioned(V1), versioned(V2)))).await.expect("the copy by reference to a named version");
    assert_eq!(kept.version_id, V2);
    assert!(sets.get_object_info(&ctx, BUCKET, &name, named_version_of(V2)).await.is_ok());
    assert!(sets.get_object_info(&ctx, BUCKET, &name, named_version_of(V1)).await.is_ok(), "the version it was made from stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_uploads_of_an_object_are_listed_and_aborted_by_the_set_of_the_object() {
    let (_server, sets) = two_set_pool("sets-uploads", false).await;
    let ctx = Ctx::background();
    let name = names_in_set(&sets, 1, 1).remove(0);
    let upload = sets.new_multipart_upload(&ctx, BUCKET, &name, ObjectOptions::default()).await.expect("an upload");
    let args = || ListUploadsArgs { bucket: BUCKET, prefix: &name, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 100 };

    let listed = sets.list_multipart_uploads(args()).await.expect("the list");
    assert_eq!(listed.uploads.iter().map(|info| info.upload_id.clone()).collect::<Vec<_>>(), vec![upload.upload_id.clone()]);

    sets.abort_multipart_upload(UploadRef::new(BUCKET, &name, &upload.upload_id), ObjectOptions::default()).await.expect("the abort");
    assert!(sets.list_multipart_uploads(args()).await.expect("the list").uploads.is_empty());
    assert!(sets.abort_multipart_upload(UploadRef::new(BUCKET, &name, &upload.upload_id), ObjectOptions::default()).await.is_err(), "an upload that is gone cannot be aborted again");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sets_refuse_to_delete_all_versions_of_an_object_at_once() {
    let (server, sets) = two_set_pool("sets-delete-all", false).await;
    server.put_object(BUCKET, "kept", b"data").await;

    let refused = sets.delete_object(&Ctx::background(), BUCKET, "kept", ObjectOptions { delete_all_versions: true, ..Default::default() }).await;

    assert!(refused.is_err());
    assert_eq!(read_through_sets(&sets, "kept").await, b"data", "nothing was deleted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_of_an_exact_key_by_the_prefix_delete_is_a_delete_of_one_object() {
    let (server, sets) = two_set_pool("sets-delete-exact", false).await;
    let ctx = Ctx::background();
    let (exact, longer) = ("report".to_string(), "report-2".to_string());
    server.put_object(BUCKET, &exact, b"one").await;
    server.put_object(BUCKET, &longer, b"two").await;

    sets.delete_object(&ctx, BUCKET, &exact, ObjectOptions { delete_prefix: true, delete_prefix_object: true, ..Default::default() }).await.expect("the delete");

    assert!(sets.get_object_info(&ctx, BUCKET, &exact, ObjectOptions::default()).await.is_err(), "the object is gone");
    assert!(sets.get_object_info(&ctx, BUCKET, &longer, ObjectOptions::default()).await.is_ok(), "an object whose name only starts with the key stays");
}
