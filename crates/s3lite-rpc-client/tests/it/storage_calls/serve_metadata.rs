use crate::common::*;
use s3lite_ports::ports::storage::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_grid::internal::grid::{RemoteErr, TestGrid, setup_test_grid};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageCacheInfo, DataUsageEntry};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use crate::storage_calls::constants::DISK;
use crate::storage_calls::verdict::Verdict;
use crate::storage_calls::metadata_logs::MetadataLogs;

pub(super) async fn pair() -> (TestGrid, StorageRESTClient) {
    env();
    let grid = setup_test_grid(2).await.unwrap();
    let endpoint = new_endpoint(&format!("{}{DISK}", grid.hosts[1])).unwrap();
    let client = new_storage_rest_client(endpoint, false, &grid.managers[0], rpc_host()).unwrap();
    grid.managers[0].connection(&grid.hosts[1]).unwrap().wait_for_connect(Ctx::background()).await.unwrap();
    client.set_disk_id("disk-1");
    (grid, client)
}

pub(super) fn typed(error: &anyhow::Error, want: &StorageError) -> bool {
    s3lite_errkit::find::<_, StorageError>(error) == Some(want)
}

fn fail_with(error: StorageError) -> Option<RemoteErr> {
    Some(RemoteErr(error.to_string()))
}

fn mv() -> RenameMove {
    RenameMove { src: StoragePath::new("src-vol", "src/path"), dst: StoragePath::new("dst-vol", "dst/path") }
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

pub(super) async fn ns_scanner_answer(options: NsScannerOptions, out: mpsc::Sender<NsScannerResp>, failing: bool) -> Option<RemoteErr> {
    if options.disk_id == "no-final" {
        return None;
    }
    let _ = out.send(NsScannerResp { update: Some(Box::new(DataUsageEntry { size: 7, ..Default::default() })), final_: None }).await;
    let cache = DataUsageCache { info: DataUsageCacheInfo { name: "scanned".into(), ..Default::default() }, ..Default::default() };
    let _ = out.send(NsScannerResp { update: None, final_: Some(Box::new(cache)) }).await;
    failing.then(|| RemoteErr(StorageError::DiskNotFound.to_string()))
}

pub(super) fn register_list_dir(manager: &grid::Manager, fail_next: &Arc<Mutex<bool>>) {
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

pub(super) fn register_check_parts(manager: &grid::Manager, fail_next: &Arc<Mutex<bool>>) {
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
