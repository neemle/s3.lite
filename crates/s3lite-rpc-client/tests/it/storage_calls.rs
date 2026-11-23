//! Every call of the remote drive (`StorageAPI` of `StorageRESTClient`): what it sends over the grid or REST, what it
//! makes of the answer, and what it does when the peer says no. The client is always used through the trait object the
//! erasure sets hold.
use crate::common::{FakeServer, Reply, Seen, dead_addr, env, handle, rpc_host, storage_client, storage_client_at};
use s3lite_rpc_client::cmd::storage_rest_client::{StorageRESTClient, new_storage_rest_client};
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, setup_test_grid, RemoteErr, TestGrid};
use anyhow::anyhow;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath,
    VersionLoc,
};
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, FileInfo, FileInfoVersions,
    ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts,
    VolInfo,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::cmd::storage_rest_client::{
    MsgpType, STORAGE_CHECK_PARTS_RPC, STORAGE_DELETE_FILE_RPC, STORAGE_DELETE_VERSION_RPC,
    STORAGE_DISK_INFO_RPC, STORAGE_LIST_DIR_RPC, STORAGE_NS_SCANNER_RPC, STORAGE_READ_ALL_RPC,
    STORAGE_READ_VERSION_RPC, STORAGE_READ_XLRPC, STORAGE_RENAME_DATA_INLINE_RPC,
    STORAGE_RENAME_DATA_RPC, STORAGE_RENAME_FILE_RPC, STORAGE_RENAME_PART_RPC,
    STORAGE_STAT_VOL_RPC, STORAGE_UPDATE_METADATA_RPC, STORAGE_WRITE_ALL_RPC,
    STORAGE_WRITE_METADATA_RPC, msgp_marshal,
};
use s3lite_rpc_proto::cmd::{
    NsScannerOptions, NsScannerResp, STORAGE_REST_BITROT_HASH, STORAGE_REST_COUNT,
    STORAGE_REST_GLOB, STORAGE_REST_METHOD_APPEND_FILE, STORAGE_REST_METHOD_CREATE_FILE,
    STORAGE_REST_METHOD_DELETE_VERSIONS, STORAGE_REST_METHOD_READ_PARTS,
    STORAGE_REST_METHOD_READ_VERSION, STORAGE_REST_METHOD_READ_XL,
    STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_VERIFY_FILE,
    STORAGE_REST_TOTAL_VERSIONS, STORAGE_REST_VERSION_ID,
};
use s3lite_types::cmd::{
    CheckPartsHandlerParams, DeleteFileHandlerParams, DeleteVersionHandlerParams,
    DeleteVersionsErrsResp, HTTPRangeSpecMethods, ListDirResult, MetadataHandlerParams,
    ReadAllHandlerParams, ReadPartsResp, RenameDataHandlerParams, RenameDataInlineHandlerParams,
    RenameFileHandlerParams, RenamePartHandlerParams, WriteAllHandlerParams, endpoint,
};
use s3lite_types::cmd::endpoint::new_endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageCacheInfo, DataUsageEntry};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

const DISK: &str = "/data/disk1";

async fn pair() -> (TestGrid, StorageRESTClient) {
    env();
    let grid = setup_test_grid(2).await.unwrap();
    let endpoint = new_endpoint(&format!("{}{DISK}", grid.hosts[1])).unwrap();
    let client = new_storage_rest_client(endpoint, false, &grid.managers[0], rpc_host()).unwrap();
    grid.managers[0].connection(&grid.hosts[1]).unwrap().wait_for_connect(Ctx::background()).await.unwrap();
    client.set_disk_id("disk-1");
    (grid, client)
}

fn typed(error: &anyhow::Error, want: &StorageError) -> bool {
    s3lite_errkit::find::<_, StorageError>(error) == Some(want)
}

fn fail_with(error: StorageError) -> Option<RemoteErr> {
    Some(RemoteErr(error.to_string()))
}

fn mv() -> RenameMove {
    RenameMove { src: StoragePath::new("src-vol", "src/path"), dst: StoragePath::new("dst-vol", "dst/path") }
}

// Registers one unary drive call that records its parameters in a list and answers `answer`.
macro_rules! serve {
    ($grid:expr, $rpc:expr, $record:expr, $verdict:expr) => {{
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let verdict = $verdict.clone();
        $rpc.register_handler(
            &$grid.managers[1],
            Arc::new(move |parameters| {
                log.lock().unwrap().push($record(parameters));
                (grib(), verdict.lock().unwrap().clone().and_then(fail_with))
            }),
            &[DISK],
        )
        .unwrap();
        seen
    }};
}

type CallLog<T> = Arc<Mutex<Vec<T>>>;
type Verdict = Arc<Mutex<Option<StorageError>>>;

// What the far drive saw of each metadata call.
struct MetadataLogs {
    write: CallLog<(String, String, String, String)>,
    update: CallLog<(String, String)>,
    delete: CallLog<(String, String, bool)>,
    rename: CallLog<(String, String, String, String)>,
    part: CallLog<(String, String, Vec<u8>, String)>,
    write_all: CallLog<(String, String, Vec<u8>)>,
    delete_file: CallLog<(String, String, bool)>,
}

fn serve_metadata_calls(grid: &TestGrid, verdict: &Verdict) -> MetadataLogs {
    MetadataLogs {
        write: serve!(grid, STORAGE_WRITE_METADATA_RPC, |test_part: &mut MetadataHandlerParams| (test_part.disk_id.clone(), test_part.orig_volume.clone(), test_part.volume.clone(), test_part.file_path.clone()), verdict),
        update: serve!(grid, STORAGE_UPDATE_METADATA_RPC, |test_part: &mut MetadataHandlerParams| (test_part.volume.clone(), test_part.file_path.clone()), verdict),
        delete: serve!(grid, STORAGE_DELETE_VERSION_RPC, |test_part: &mut DeleteVersionHandlerParams| (test_part.volume.clone(), test_part.file_path.clone(), test_part.force_del_marker), verdict),
        rename: serve!(grid, STORAGE_RENAME_FILE_RPC, |test_part: &mut RenameFileHandlerParams| (test_part.src_volume.clone(), test_part.src_file_path.clone(), test_part.dst_volume.clone(), test_part.dst_file_path.clone()), verdict),
        part: serve!(grid, STORAGE_RENAME_PART_RPC, |test_part: &mut RenamePartHandlerParams| (test_part.src_volume.clone(), test_part.dst_file_path.clone(), test_part.meta.clone(), test_part.skip_parent.clone()), verdict),
        write_all: serve!(grid, STORAGE_WRITE_ALL_RPC, |test_part: &mut WriteAllHandlerParams| (test_part.volume.clone(), test_part.file_path.clone(), test_part.buf.clone()), verdict),
        delete_file: serve!(grid, STORAGE_DELETE_FILE_RPC, |test_part: &mut DeleteFileHandlerParams| (test_part.volume.clone(), test_part.file_path.clone(), test_part.opts.immediate), verdict),
    }
}

async fn first_metadata_results(api: &dyn StorageAPI, ctx: &Ctx) -> Vec<anyhow::Result<()>> {
    vec![
        api.write_metadata(ctx, "orig".into(), StoragePath::new("vol", "obj"), FileInfo::default()).await,
        api.update_metadata(ctx, StoragePath::new("vol", "obj"), FileInfo::default(), UpdateMetadataOpts::default()).await,
        api.delete_version(ctx, StoragePath::new("vol", "obj"), FileInfo::default(), DeleteVersionOpts { force_del_marker: true, opts: DeleteOptions::default() }).await,
        api.rename_file(ctx, mv()).await,
    ]
}

async fn second_metadata_results(api: &dyn StorageAPI, ctx: &Ctx, immediate: bool) -> Vec<anyhow::Result<()>> {
    vec![
        api.rename_part(ctx, mv(), b"meta".to_vec(), "parent".into()).await,
        api.write_all(ctx, "vol".into(), "file".into(), b"bytes".to_vec()).await,
        api.delete(ctx, "vol".into(), "file".into(), DeleteOptions { immediate, ..Default::default() }).await,
    ]
}

fn check_metadata_results(results: Vec<anyhow::Result<()>>, failing: bool) {
    for result in results {
        if failing {
            assert!(typed(&result.unwrap_err(), &StorageError::FaultyDisk));
        } else {
            result.unwrap();
        }
    }
}

async fn run_metadata_rounds(api: &dyn StorageAPI, ctx: &Ctx, verdict: &Verdict) {
    for round in 0..2 {
        if round == 1 {
            *verdict.lock().unwrap() = Some(StorageError::FaultyDisk);
        }
        let mut results = first_metadata_results(api, ctx).await;
        results.extend(second_metadata_results(api, ctx, round == 0).await);
        check_metadata_results(results, round == 1);
    }
}

fn assert_metadata_logs(logs: &MetadataLogs) {
    assert_eq!(logs.write.lock().unwrap()[0], ("disk-1".to_string(), "orig".to_string(), "vol".to_string(), "obj".to_string()));
    assert_eq!(logs.update.lock().unwrap()[0], ("vol".to_string(), "obj".to_string()));
    assert_eq!(logs.delete.lock().unwrap()[0], ("vol".to_string(), "obj".to_string(), true));
    assert_eq!(logs.rename.lock().unwrap()[0], ("src-vol".to_string(), "src/path".to_string(), "dst-vol".to_string(), "dst/path".to_string()));
    assert_eq!(logs.part.lock().unwrap()[0], ("src-vol".to_string(), "dst/path".to_string(), b"meta".to_vec(), "parent".to_string()));
    assert_eq!(logs.write_all.lock().unwrap()[0], ("vol".to_string(), "file".to_string(), b"bytes".to_vec()));
    assert_eq!(logs.delete_file.lock().unwrap().iter().map(|call| call.2).collect::<Vec<_>>(), vec![true, false]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_calls_send_their_parameters_and_map_the_error_of_the_drive() {
    let (grid, client) = pair().await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    let verdict = Arc::new(Mutex::new(None::<StorageError>));
    let logs = serve_metadata_calls(&grid, &verdict);
    run_metadata_rounds(api, &ctx, &verdict).await;
    assert_metadata_logs(&logs);
    grid.cleanup();
}

fn grib() -> grid::NoPayload {
    grid::NoPayload {}
}

fn failer(verdict: &Verdict) -> impl Fn() -> Option<RemoteErr> + Clone + Send + Sync + 'static {
    let verdict = verdict.clone();
    move || verdict.lock().unwrap().clone().and_then(fail_with)
}

fn serve_file_reads(grid: &TestGrid, verdict: &Verdict) {
    let fail = failer(verdict);
    STORAGE_READ_VERSION_RPC
        .register_handler(&grid.managers[1], Arc::new({ let fail = fail.clone(); move |mss: &mut grid::MSS| (FileInfo { volume: mss.get_value(STORAGE_REST_VERSION_ID), ..Default::default() }, fail()) }), &[DISK])
        .unwrap();
    STORAGE_READ_XLRPC
        .register_handler(&grid.managers[1], Arc::new({ let fail = fail.clone(); move |_: &mut grid::MSS| (RawFileInfo { buf: Some(b"xl".to_vec()), ..Default::default() }, fail()) }), &[DISK])
        .unwrap();
    STORAGE_READ_ALL_RPC
        .register_handler(&grid.managers[1], Arc::new({ let fail = fail.clone(); move |_: &mut ReadAllHandlerParams| (grid::Bytes(Some(b"all".to_vec())), fail()) }), &[DISK])
        .unwrap();
}

fn serve_volume_and_renames(grid: &TestGrid, verdict: &Verdict) {
    let fail = failer(verdict);
    STORAGE_STAT_VOL_RPC
        .register_handler(&grid.managers[1], Arc::new({ let fail = fail.clone(); move |_: &mut grid::MSS| (VolInfo::default(), fail()) }), &[DISK])
        .unwrap();
    STORAGE_RENAME_DATA_RPC
        .register_handler(&grid.managers[1], Arc::new({ let fail = fail.clone(); move |part: &mut RenameDataHandlerParams| (RenameDataResp { sign: part.dst_path.as_bytes().to_vec(), ..Default::default() }, fail()) }), &[DISK])
        .unwrap();
    STORAGE_RENAME_DATA_INLINE_RPC
        .register_handler(&grid.managers[1], Arc::new({ let fail = fail.clone(); move |part: &mut RenameDataInlineHandlerParams| (RenameDataResp { sign: part.rename_data_handler_params.src_path.as_bytes().to_vec(), ..Default::default() }, fail()) }), &[DISK])
        .unwrap();
}

fn assert_missing<T>(result: anyhow::Result<T>) {
    assert!(typed(&result.err().unwrap(), &StorageError::FileNotFound));
}

async fn check_read_version(api: &dyn StorageAPI, ctx: &Ctx, failing: bool) {
    let location = VersionLoc { origvolume: String::new(), path: StoragePath::new("vol", "obj"), version_id: "v1".into() };
    let version = api.read_version(ctx, location, ReadOptions::default()).await;
    if failing {
        assert_missing(version);
    } else {
        assert_eq!(version.unwrap().volume, "v1");
    }
}

async fn check_read_xl_and_all(api: &dyn StorageAPI, ctx: &Ctx, failing: bool) {
    let xl = api.read_xl(ctx, "vol".into(), "obj".into(), false).await;
    let all = api.read_all(ctx, "vol".into(), "obj".into()).await;
    if failing {
        assert_missing(xl);
        assert_missing(all);
    } else {
        assert_eq!(xl.unwrap().buf.as_deref(), Some(&b"xl"[..]));
        assert_eq!(all.unwrap(), b"all");
    }
}

async fn check_stat_vol(api: &dyn StorageAPI, ctx: &Ctx, failing: bool) {
    let vol = api.stat_vol(ctx, "vol".into()).await;
    if failing {
        assert_missing(vol);
    } else {
        vol.unwrap();
    }
}

async fn check_renames(api: &dyn StorageAPI, ctx: &Ctx, failing: bool) {
    let plain = api.rename_data(ctx, mv(), FileInfo::default(), RenameOptions::default()).await;
    let inline_info = FileInfo { data: Some(b"inline".to_vec()), ..Default::default() };
    let inline = api.rename_data(ctx, mv(), inline_info, RenameOptions::default()).await;
    if failing {
        assert_missing(plain);
        assert_missing(inline);
    } else {
        assert_eq!(plain.unwrap().sign, b"dst/path");
        assert_eq!(inline.unwrap().sign, b"src/path");
    }
}

async fn check_read_round(api: &dyn StorageAPI, ctx: &Ctx, failing: bool) {
    check_read_version(api, ctx, failing).await;
    check_read_xl_and_all(api, ctx, failing).await;
    check_stat_vol(api, ctx, failing).await;
    check_renames(api, ctx, failing).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reads_over_the_grid_return_what_the_drive_answers() {
    let (grid, client) = pair().await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    let verdict = Arc::new(Mutex::new(None::<StorageError>));
    serve_file_reads(&grid, &verdict);
    serve_volume_and_renames(&grid, &verdict);

    for round in 0..2 {
        if round == 1 {
            *verdict.lock().unwrap() = Some(StorageError::FileNotFound);
        }
        check_read_round(api, &ctx, round == 1).await;
    }
    grid.cleanup();
}

async fn list_dir_answer(parameters: grid::MSS, out: mpsc::Sender<ListDirResult>, failing: bool) -> Option<RemoteErr> {
    let _ = out.send(ListDirResult { entries: vec![parameters.get_value(STORAGE_REST_COUNT), "b/".into()], ..Default::default() }).await;
    failing.then(|| RemoteErr(StorageError::VolumeNotFound.to_string()))
}

async fn check_parts_answer(out: mpsc::Sender<CheckPartsResp>, failing: bool) -> Option<RemoteErr> {
    let _ = out.send(CheckPartsResp { results: vec![1, 2, 3], ..Default::default() }).await;
    failing.then(|| RemoteErr(StorageError::FileCorrupt.to_string()))
}

async fn ns_scanner_answer(options: NsScannerOptions, out: mpsc::Sender<NsScannerResp>, failing: bool) -> Option<RemoteErr> {
    if options.disk_id == "no-final" {
        return None;
    }
    let _ = out.send(NsScannerResp { update: Some(Box::new(DataUsageEntry { size: 7, ..Default::default() })), final_: None }).await;
    let cache = DataUsageCache { info: DataUsageCacheInfo { name: "scanned".into(), ..Default::default() }, ..Default::default() };
    let _ = out.send(NsScannerResp { update: None, final_: Some(Box::new(cache)) }).await;
    failing.then(|| RemoteErr(StorageError::DiskNotFound.to_string()))
}

fn register_list_dir(manager: &grid::Manager, fail_next: &Arc<Mutex<bool>>) {
    let failing = fail_next.clone();
    STORAGE_LIST_DIR_RPC
        .register(
            manager,
            Arc::new(move |_ctx: Ctx, parameters: grid::MSS, out: mpsc::Sender<ListDirResult>| {
                let failing = *failing.lock().unwrap();
                Box::pin(list_dir_answer(parameters, out, failing))
            }),
            &[DISK],
        )
        .unwrap();
}

fn register_check_parts(manager: &grid::Manager, fail_next: &Arc<Mutex<bool>>) {
    let failing = fail_next.clone();
    STORAGE_CHECK_PARTS_RPC
        .register(
            manager,
            Arc::new(move |_ctx: Ctx, _parameters: CheckPartsHandlerParams, out: mpsc::Sender<CheckPartsResp>| {
                let failing = *failing.lock().unwrap();
                Box::pin(check_parts_answer(out, failing))
            }),
            &[DISK],
        )
        .unwrap();
}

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

// ---- the calls that go over REST ----

const REST_DISK: &str = "/data/rest-disk";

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
fn error_answers() -> [(Reply, &'static str); 5] {
    [
        (Reply::ok(&[&[1u8][..], StorageError::DiskFull.to_string().as_bytes()].concat()), "error text"),
        (filled(&[0xc1, 0xc1]), "garbage msgp"),
        (Reply::ok(&[32, 32]), "no answer"),
        (Reply::ok(&[9]), "unknown filler"),
        (Reply::status(500, "boom"), "http 500"),
    ]
}

async fn check_failed_file_reads(api: &dyn StorageAPI, ctx: &Ctx, label: &str) {
    let location = VersionLoc { origvolume: String::new(), path: StoragePath::new("vol", "obj"), version_id: String::new() };
    assert!(api.read_version(ctx, location, ReadOptions { read_data: true, ..Default::default() }).await.is_err(), "{label}");
    assert!(api.read_xl(ctx, "vol".into(), "obj".into(), true).await.is_err(), "{label}");
    assert!(api.verify_file(ctx, "vol".into(), "obj".into(), FileInfo::default()).await.is_err(), "{label}");
}

async fn check_failed_part_reads(api: &dyn StorageAPI, ctx: &Ctx, label: &str) {
    assert!(api.read_parts(ctx, "vol".into(), vec!["p".into()]).await.is_err(), "{label}");
    assert!(api.stat_info_file(ctx, "vol".into(), "obj".into(), false).await.is_err(), "{label}");
}

async fn check_failed_bulk_calls(api: &dyn StorageAPI, ctx: &Ctx, label: &str) {
    // these two read no payload: garbage behind the filler protocol is fine
    assert_eq!(api.delete_bulk(ctx, "vol".into(), vec!["a".into()]).await.is_err(), label != "garbage msgp", "{label}");
    assert_eq!(api.clean_abandoned_data(ctx, "vol".into(), "obj".into()).await.is_err(), label != "garbage msgp", "{label}");
}

async fn check_failed_append_and_versions(api: &dyn StorageAPI, ctx: &Ctx, label: &str) {
    // an append reads no answer body: only the status of the response can fail it
    assert_eq!(api.append_file(ctx, "vol".into(), "obj".into(), vec![1]).await.is_err(), label == "http 500", "{label}");
    let errors = api.delete_versions(ctx, "vol".into(), vec![FileInfoVersions::default()], DeleteOptions::default()).await;
    assert!(errors[0].is_some(), "{label}");
}

async fn check_error_answer(answer: Reply, label: &str) {
    let reply = Arc::new(Mutex::new(Some(answer)));
    let responder = reply.clone();
    let server = FakeServer::start(move |_| {
        let guard = responder.lock().unwrap();
        let reply = guard.as_ref().unwrap();
        Reply { status: reply.status, body: reply.body.clone() }
    })
    .await;
    let client = storage_client(&server, REST_DISK, false).await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    check_failed_file_reads(api, &ctx, label).await;
    check_failed_part_reads(api, &ctx, label).await;
    check_failed_bulk_calls(api, &ctx, label).await;
    check_failed_append_and_versions(api, &ctx, label).await;
}

// a peer that is gone: every call fails, and a delete of several versions fails for each of them
async fn check_gone_peer() {
    let gone = dead_addr();
    let client = storage_client_at(&gone.to_string(), REST_DISK, false).await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    let errors = api.delete_versions(&ctx, "vol".into(), vec![FileInfoVersions::default(), FileInfoVersions::default()], DeleteOptions::default()).await;
    assert!(errors.iter().all(Option::is_some));
    let cancelled = Ctx::background().child();
    cancelled.cancel();
    let errors = api.delete_versions(&cancelled, "vol".into(), vec![FileInfoVersions::default()], DeleteOptions::default()).await;
    assert!(errors[0].is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rest_calls_report_an_error_answer_a_broken_body_and_a_peer_that_is_gone() {
    for (answer, label) in error_answers() {
        check_error_answer(answer, label).await;
    }
    check_gone_peer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_disk_info_and_the_bulk_file_calls_are_the_same_through_the_trait_object() {
    let (grid, client) = pair().await;
    let api: &dyn StorageAPI = &client;
    STORAGE_DISK_INFO_RPC
        .register_handler(&grid.managers[1], Arc::new(|_: &mut DiskInfoOptions| (DiskInfo { id: "disk-x".into(), ..Default::default() }, None)), &[DISK])
        .unwrap();
    assert_eq!(api.disk_info(&Ctx::background(), DiskInfoOptions::default()).await.unwrap().id, "disk-x");
    grid.cleanup();

    // the REST calls: the data of a file in and out
    let server = FakeServer::start(|seen| if seen.path.ends_with(STORAGE_REST_METHOD_CREATE_FILE) { Reply::ok(&[32, 0]) } else { Reply::ok(b"abcdef") }).await;
    let client = storage_client(&server, DISK, false).await;
    let api: &dyn StorageAPI = &client;
    let ctx = Ctx::background();
    let mut buffer = [0u8; 6];
    let mut verifier = s3lite_types::reloc::erasure::new_bitrot_verifier(s3lite_types::reloc::erasure::SHA256, vec![1, 2, 3]);
    assert_eq!(api.read_file(&ctx, StoragePath::new("vol", "obj"), FileSlice { offset: 0, buf: &mut buffer }, Some(&mut verifier)).await.unwrap(), 6);
    assert_eq!(&buffer, b"abcdef");
    let mut source = std::io::Cursor::new(b"data".to_vec());
    api.create_file(&ctx, String::new(), StoragePath::new("vol", "obj"), FileSource { size: 4, reader: &mut source }).await.unwrap();
    let mut stream = api.read_file_stream(&ctx, StoragePath::new("vol", "obj"), 0, 6).await.unwrap();
    let mut body = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut body).await.unwrap();
    assert_eq!(body, b"abcdef");
    let seen = server.calls();
    assert_eq!(seen[0].query.get(STORAGE_REST_BITROT_HASH).map(String::as_str), Some("010203"));
}
