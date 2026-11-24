use crate::it_tests::common::*;
use s3lite_ports::ports::storage::*;
use crate::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_grid::internal::grid::{RemoteErr, TestGrid};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use crate::it_tests::storage_calls::constants::{DISK, REST_DISK};
use crate::it_tests::storage_calls::serve_metadata::{ns_scanner_answer, pair, register_check_parts, register_list_dir, typed};

fn register_ns_scanner(manager: &grid::Manager, fail_next: &Arc<Mutex<bool>>) {
    let failing = fail_next.clone();
    STORAGE_NS_SCANNER_RPC
        .register(
            manager,
            Arc::new(move |_ctx: Ctx, options: NsScannerOptions, out: mpsc::Sender<NsScannerResp>| {
                let failing = *failing.lock().unwrap();
                Box::pin(ns_scanner_answer(options, out, failing))
            }),
            &[DISK],
        )
        .unwrap();
}

// the caller takes the capacities of a stream from its own manager: both nodes register the handlers
fn register_stream_handlers(grid: &TestGrid, fail_next: &Arc<Mutex<bool>>) {
    for manager in [&grid.managers[0], &grid.managers[1]] {
        register_list_dir(manager, fail_next);
        register_check_parts(manager, fail_next);
        register_ns_scanner(manager, fail_next);
    }
}

fn scanner_options(updates: Option<mpsc::Sender<DataUsageEntry>>) -> NSScannerOpts {
    NSScannerOpts { updates, scan_mode: s3lite_admin_types::HealScanMode(1), should_sleep: Box::new(|| false) }
}

async fn check_list_and_parts(api: &dyn StorageAPI, ctx: &Ctx) {
    let listed = api.list_dir(ctx, "orig".into(), StoragePath::new("vol", "dir"), 5).await.unwrap();
    assert_eq!(listed, vec!["5".to_string(), "b/".to_string()]);
    let checked = api.check_parts(ctx, "vol".into(), "obj".into(), FileInfo::default()).await.unwrap();
    assert_eq!(checked.results, vec![1, 2, 3]);
}

async fn check_scanner(api: &dyn StorageAPI, ctx: &Ctx) {
    let (updates, mut seen) = mpsc::channel(4);
    let scanned = api.ns_scanner(ctx, DataUsageCache::default(), scanner_options(Some(updates))).await.unwrap();
    assert_eq!(scanned.info.name, "scanned");
    assert_eq!(seen.recv().await.unwrap().size, 7);
    // without a receiver for the updates the scan still ends with its cache
    assert_eq!(api.ns_scanner(ctx, DataUsageCache::default(), scanner_options(None)).await.unwrap().info.name, "scanned");
}

// a drive that ends the scan without a final cache
async fn check_scanner_without_final_cache(api: &dyn StorageAPI, client: &StorageRESTClient, ctx: &Ctx) {
    client.set_disk_id("no-final");
    assert_eq!(api.ns_scanner(ctx, DataUsageCache::default(), scanner_options(None)).await.unwrap_err().to_string(), "no final cache");
    client.set_disk_id("disk-1");
}

async fn check_failing_streams(api: &dyn StorageAPI, ctx: &Ctx) {
    assert!(typed(&api.list_dir(ctx, String::new(), StoragePath::new("vol", "dir"), 1).await.unwrap_err(), &StorageError::VolumeNotFound));
    assert!(typed(&api.check_parts(ctx, "vol".into(), "obj".into(), FileInfo::default()).await.unwrap_err(), &StorageError::FileCorrupt));
    assert!(typed(&api.ns_scanner(ctx, DataUsageCache::default(), scanner_options(None)).await.unwrap_err(), &StorageError::DiskNotFound));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_listing_the_scanner_and_the_part_check_stream_their_answers() {
    let (grid, client) = pair().await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    let fail_next = Arc::new(Mutex::new(false));
    register_stream_handlers(&grid, &fail_next);

    check_list_and_parts(api, &ctx).await;
    check_scanner(api, &ctx).await;
    check_scanner_without_final_cache(api, &client, &ctx).await;
    *fail_next.lock().unwrap() = true;
    check_failing_streams(api, &ctx).await;
    grid.cleanup();
}

async fn walk_dir_answer(payload: Vec<u8>, out: mpsc::Sender<Vec<u8>>) -> Option<RemoteErr> {
    let mut options = WalkDirOptions::default();
    if options.unmarshal_msg(&payload).is_err() {
        return Some(RemoteErr("bad options".to_string()));
    }
    for chunk in ["first ", "second"] {
        let _ = out.send(chunk.as_bytes().to_vec()).await;
    }
    (options.base_dir == "fail").then(|| RemoteErr(StorageError::VolumeNotFound.to_string()))
}

fn register_walk_dir(grid: &TestGrid) {
    let handle: grid::StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, out: mpsc::Sender<Vec<u8>>| Box::pin(walk_dir_answer(payload, out)));
    for manager in [&grid.managers[0], &grid.managers[1]] {
        manager.register_streaming_handler(grid::HANDLER_WALK_DIR, grid::StreamHandler { handle: handle.clone(), subroute: DISK.to_string(), out_capacity: 2 }).unwrap();
    }
}

async fn check_walk_dir_output(api: &dyn StorageAPI) {
    use tokio::io::AsyncReadExt;
    let (writer, mut reader) = tokio::io::duplex(1024);
    api.walk_dir(&Ctx::background(), WalkDirOptions { bucket: "vol".into(), base_dir: "dir".into(), ..Default::default() }, &mut { writer }).await.unwrap();
    let mut text = String::new();
    reader.read_to_string(&mut text).await.unwrap();
    assert_eq!(text, "first second");
}

async fn check_walk_dir_failures(api: &dyn StorageAPI) {
    let (writer, _reader) = tokio::io::duplex(1024);
    let error = api.walk_dir(&Ctx::background(), WalkDirOptions { bucket: "vol".into(), base_dir: "fail".into(), ..Default::default() }, &mut { writer }).await.unwrap_err();
    assert!(typed(&error, &StorageError::VolumeNotFound), "{error:?}");
    // a writer that is closed: the walk reports it
    let (writer, reader) = tokio::io::duplex(8);
    drop(reader);
    let error = api.walk_dir(&Ctx::background(), WalkDirOptions { bucket: "vol".into(), base_dir: "dir".into(), ..Default::default() }, &mut { writer }).await.unwrap_err();
    assert!(!error.to_string().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn walking_a_directory_streams_the_entries_into_the_writer() {
    let (grid, client) = pair().await;
    let api: &dyn StorageAPI = &client;
    register_walk_dir(&grid);
    check_walk_dir_output(api).await;
    check_walk_dir_failures(api).await;
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_remote_drive_does_not_offer_is_refused_and_the_plain_properties_report_the_endpoint() {
    let (grid, client) = pair().await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    assert!(api.make_vol(&ctx, "v".into()).await.is_err());
    assert!(api.make_vol_bulk(&ctx, vec!["v".into()]).await.is_err());
    assert!(api.list_vols(&ctx).await.is_err());
    assert!(api.delete_vol(&ctx, "v".into(), true).await.is_err());
    assert!(api.healing().is_none());
    assert_eq!(api.get_disk_loc(), (-1, -1, -1));
    assert!(!api.is_local());
    assert_eq!(api.hostname(), grid.hosts[1].trim_start_matches("http://"));
    assert_eq!(api.endpoint().path, DISK);
    assert!(api.string().contains(DISK));
    assert!(api.is_online());
    assert_eq!(api.get_disk_id().unwrap(), "disk-1");
    api.set_disk_id("disk-2");
    assert_eq!(api.get_disk_id().unwrap(), "disk-2");
    let _ = api.last_conn();
    api.close().unwrap();
    grid.cleanup();
}

fn msgp<T: MsgpType>(value: &T) -> Vec<u8> {
    msgp_marshal(value).unwrap()
}

// The answer of the filler protocol: a filler byte, then 0 and the payload.
fn filled(payload: &[u8]) -> Reply {
    Reply::ok(&[&[32u8, 0][..], payload].concat())
}

fn rest_reply(seen: &Seen) -> Reply {
    match seen.path.rsplit('/').next().unwrap() {
        name if name == STORAGE_REST_METHOD_READ_VERSION.trim_start_matches('/') => Reply::ok(&msgp(&FileInfo { volume: "read-version".into(), ..Default::default() })),
        name if name == STORAGE_REST_METHOD_READ_XL.trim_start_matches('/') => Reply::ok(&msgp(&RawFileInfo { buf: Some(b"xl-bytes".to_vec()), ..Default::default() })),
        name if name == STORAGE_REST_METHOD_VERIFY_FILE.trim_start_matches('/') => filled(&msgp(&CheckPartsResp { results: vec![4, 5], ..Default::default() })),
        name if name == STORAGE_REST_METHOD_READ_PARTS.trim_start_matches('/') => filled(&msgp(&ReadPartsResp { infos: vec![Some(Box::new(ObjectPartInfo { number: 3, ..Default::default() })), None] })),
        name if name == STORAGE_REST_METHOD_STAT_INFO_FILE.trim_start_matches('/') => filled(&[msgp(&StatInfo { name: "a".into(), ..Default::default() }), msgp(&StatInfo { name: "b".into(), ..Default::default() })].concat()),
        name if name == STORAGE_REST_METHOD_DELETE_VERSIONS.trim_start_matches('/') => {
            filled(&msgp(&DeleteVersionsErrsResp { errs: vec![String::new(), StorageError::FileNotFound.to_string()] }))
        }
        name if name == STORAGE_REST_METHOD_APPEND_FILE.trim_start_matches('/') => Reply::ok(&[]),
        _ => filled(&[]),
    }
}

async fn check_rest_file_reads(api: &dyn StorageAPI, ctx: &Ctx) {
    let location = VersionLoc { origvolume: "o".into(), path: StoragePath::new("vol", "obj"), version_id: "v".into() };
    assert_eq!(api.read_version(ctx, location, ReadOptions { read_data: true, ..Default::default() }).await.unwrap().volume, "read-version");
    assert_eq!(api.read_xl(ctx, "vol".into(), "obj".into(), true).await.unwrap().buf.as_deref(), Some(&b"xl-bytes"[..]));
    assert_eq!(api.verify_file(ctx, "vol".into(), "obj".into(), FileInfo::default()).await.unwrap().results, vec![4, 5]);
}

async fn check_rest_parts_and_stats(api: &dyn StorageAPI, ctx: &Ctx) {
    let parts = api.read_parts(ctx, "vol".into(), vec!["p1".into(), "p2".into()]).await.unwrap();
    assert_eq!((parts.len(), parts[0].as_ref().unwrap().number, parts[1].is_none()), (2, 3, true));
    let stats = api.stat_info_file(ctx, "vol".into(), "obj*".into(), true).await.unwrap();
    assert_eq!(stats.iter().map(|stat| stat.name.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
}

async fn check_rest_writes(api: &dyn StorageAPI, ctx: &Ctx) {
    api.delete_bulk(ctx, "vol".into(), vec!["a".into(), "b".into()]).await.unwrap();
    api.clean_abandoned_data(ctx, "vol".into(), "obj".into()).await.unwrap();
    api.append_file(ctx, "vol".into(), "obj".into(), b"tail".to_vec()).await.unwrap();
}

async fn check_rest_delete_versions(api: &dyn StorageAPI, ctx: &Ctx) {
    let versions = vec![FileInfoVersions::default(), FileInfoVersions::default()];
    let errors = api.delete_versions(ctx, "vol".into(), versions, DeleteOptions::default()).await;
    assert!(errors[0].is_none() && typed(errors[1].as_ref().unwrap(), &StorageError::FileNotFound));
    assert!(api.delete_versions(ctx, "vol".into(), vec![], DeleteOptions::default()).await.is_empty());
}

fn check_rest_requests(server: &FakeServer) {
    let calls = server.calls();
    let by = |method: &str| calls.iter().find(|call| call.path.ends_with(method)).unwrap().clone();
    assert_eq!(by(STORAGE_REST_METHOD_STAT_INFO_FILE).query.get(STORAGE_REST_GLOB).map(String::as_str), Some("true"));
    assert_eq!(by(STORAGE_REST_METHOD_DELETE_VERSIONS).query.get(STORAGE_REST_TOTAL_VERSIONS).map(String::as_str), Some("2"));
    assert_eq!(by(STORAGE_REST_METHOD_APPEND_FILE).body, b"tail");
    assert_eq!(by(STORAGE_REST_METHOD_READ_VERSION).query.get(STORAGE_REST_VERSION_ID).map(String::as_str), Some("v"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rest_calls_send_their_parameters_and_decode_what_comes_back() {
    let server = FakeServer::start(rest_reply).await;
    let client = storage_client(&server, REST_DISK, true).await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();

    check_rest_file_reads(api, &ctx).await;
    check_rest_parts_and_stats(api, &ctx).await;
    check_rest_writes(api, &ctx).await;
    check_rest_delete_versions(api, &ctx).await;
    check_rest_requests(&server);
}

// error markers: the typed text after 1; bodies that do not decode
pub(super) fn error_answers() -> [(Reply, &'static str); 7] {
    [
        (Reply::ok(&[&[1u8][..], StorageError::DiskFull.to_string().as_bytes()].concat()), "error text"),
        (filled(&[0xc1, 0xc1]), "garbage msgp"),
        (Reply::ok(&[32, 32]), "no answer"),
        (Reply::ok(&[9]), "unknown filler"),
        (Reply::status(500, "boom"), "http 500"),
        (Reply::cut(50, &[32]), "cut body"),
        (Reply::bad_chunks(), "bad chunks"),
    ]
}

pub(super) async fn check_failed_file_reads(api: &dyn StorageAPI, ctx: &Ctx, label: &str) {
    let location = VersionLoc { origvolume: String::new(), path: StoragePath::new("vol", "obj"), version_id: String::new() };
    assert!(api.read_version(ctx, location, ReadOptions { read_data: true, ..Default::default() }).await.is_err(), "{label}");
    assert!(api.read_xl(ctx, "vol".into(), "obj".into(), true).await.is_err(), "{label}");
    assert!(api.verify_file(ctx, "vol".into(), "obj".into(), FileInfo::default()).await.is_err(), "{label}");
}

pub(super) async fn check_failed_part_reads(api: &dyn StorageAPI, ctx: &Ctx, label: &str) {
    assert!(api.read_parts(ctx, "vol".into(), vec!["p".into()]).await.is_err(), "{label}");
    assert!(api.stat_info_file(ctx, "vol".into(), "obj".into(), false).await.is_err(), "{label}");
}

pub(super) async fn check_failed_bulk_calls(api: &dyn StorageAPI, ctx: &Ctx, label: &str) {
    // these two read no payload: garbage behind the filler protocol is fine
    assert_eq!(api.delete_bulk(ctx, "vol".into(), vec!["a".into()]).await.is_err(), label != "garbage msgp", "{label}");
    assert_eq!(api.clean_abandoned_data(ctx, "vol".into(), "obj".into()).await.is_err(), label != "garbage msgp", "{label}");
}
