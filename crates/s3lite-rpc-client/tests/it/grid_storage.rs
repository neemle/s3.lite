//! `storageRESTClient` over the grid: two in-process managers over real TCP + websocket, the fake drive is a typed
//! handler registered on the far manager under the drive's sub-route.
use crate::common::{env, eventually, rpc_host};
use s3lite_rpc_client::cmd::storage_rest_client::{StorageRESTClient, new_storage_rest_client};
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, RemoteErr, setup_test_grid, TestGrid};
use anyhow::anyhow;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::cmd::storage_rest_client;
use s3lite_rpc_client::cmd::storage_rest_client::{STORAGE_DISK_INFO_RPC, STORAGE_READ_ALL_RPC, STORAGE_STAT_VOL_RPC};
use s3lite_rpc_proto::cmd::{STORAGE_REST_DISK_ID, STORAGE_REST_VOLUME};
use s3lite_types::cmd::endpoint;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_types::cmd::{DiskInfo, DiskInfoOptions, ReadAllHandlerParams, StorageError, VolInfo};
use std::sync::{Arc, Mutex};

const DISK: &str = "/data/disk1";

/// A two node grid; the client under test lives on node 0 and talks to the drive "on" node 1.
async fn pair() -> (TestGrid, StorageRESTClient) {
    env();
    let test_setup_test_grid = setup_test_grid(2).await.unwrap();
    let endpoint = s3lite_types::cmd::new_endpoint(&format!("{}{DISK}", test_setup_test_grid.hosts[1])).unwrap();
    let storage_rest_client = new_storage_rest_client(endpoint, false, &test_setup_test_grid.managers[0], rpc_host()).unwrap();
    test_setup_test_grid.managers[0]
        .connection(&test_setup_test_grid.hosts[1])
        .unwrap()
        .wait_for_connect(Ctx::background())
        .await
        .unwrap();
    (test_setup_test_grid, storage_rest_client)
}

fn has(err: &anyhow::Error, want: &StorageError) -> bool {
    s3lite_errkit::find::<_, StorageError>(&err) == Some(want)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stat_vol_sends_the_disk_id_and_volume_and_returns_the_answer() {
    let (peer_grid, storage_rest_client) = pair().await;
    storage_rest_client.set_disk_id("disk-7");
    let got: Arc<Mutex<Option<(String, String)>>> = Arc::new(Mutex::new(None));
    let seen = got.clone();
    STORAGE_STAT_VOL_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(move |mss: &mut grid::MSS| {
                *seen.lock().unwrap() = Some((mss.get_value(STORAGE_REST_DISK_ID), mss.get_value(STORAGE_REST_VOLUME)));
                (
                    VolInfo {
                        name: "vol1".into(),
                        ..Default::default()
                    },
                    None,
                )
            }),
            &[DISK],
        )
        .unwrap();

    let vi = storage_rest_client.stat_vol(&Ctx::background(), "vol1".into()).await.unwrap();

    assert_eq!(vi.name, "vol1");
    assert_eq!(
        got.lock().unwrap().clone(),
        Some(("disk-7".to_string(), "vol1".to_string()))
    );
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_error_text_comes_back_as_the_typed_storage_error() {
    let (peer_grid, storage_rest_client) = pair().await;
    let text = StorageError::VolumeNotFound.to_string();
    STORAGE_STAT_VOL_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(move |_| (VolInfo::default(), Some(RemoteErr(text.clone())))),
            &[DISK],
        )
        .unwrap();

    let error = storage_rest_client.stat_vol(&Ctx::background(), "nope".into()).await.unwrap_err();

    assert!(has(&error, &StorageError::VolumeNotFound), "{error:?}");
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_without_the_handler_answers_invalid_handler_and_is_an_inconsistent_drive() {
    let (peer_grid, storage_rest_client) = pair().await;

    let error = storage_rest_client.stat_vol(&Ctx::background(), "vol".into()).await.unwrap_err();

    // The grid server names the missing sub-route handler ("Invalid Handler for type: ..."): like the whole-connection
    // "unknown mux handler" text it is a drive the peer does not serve, an InconsistentDisk for the caller.
    assert!(has(&error, &StorageError::InconsistentDisk), "{error:?}");
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn read_all_returns_the_bytes_of_the_handler_and_sends_volume_and_path() {
    let (peer_grid, storage_rest_client) = pair().await;
    storage_rest_client.set_disk_id("d1");
    let got: Arc<Mutex<Option<ReadAllHandlerParams>>> = Arc::new(Mutex::new(None));
    let seen = got.clone();
    STORAGE_READ_ALL_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(move |params: &mut ReadAllHandlerParams| {
                *seen.lock().unwrap() = Some(params.clone());
                (grid::Bytes(Some(b"file-content".to_vec())), None)
            }),
            &[DISK],
        )
        .unwrap();

    let data = storage_rest_client
        .read_all(&Ctx::background(), "vol".into(), "dir/xl.meta".into())
        .await
        .unwrap();

    assert_eq!(data, b"file-content");
    let params = got.lock().unwrap().clone().expect("the handler ran");
    assert_eq!(
        (params.disk_id.as_str(), params.volume.as_str(), params.file_path.as_str()),
        ("d1", "vol", "dir/xl.meta")
    );
    peer_grid.cleanup();
}

/// The far drive records the `no_op` flag of every disk info request it gets and answers with the id `disk-x`.
fn register_disk_info_recording(peer_grid: &TestGrid) -> Arc<Mutex<Vec<bool>>> {
    let hits = Arc::new(Mutex::new(Vec::<bool>::new()));
    let seen = hits.clone();
    STORAGE_DISK_INFO_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(move |disk_info_options: &mut DiskInfoOptions| {
                seen.lock().unwrap().push(disk_info_options.no_op);
                (
                    DiskInfo {
                        id: "disk-x".into(),
                        ..Default::default()
                    },
                    None,
                )
            }),
            &[DISK],
        )
        .unwrap();
    hits
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disk_info_is_cached_for_a_second_unless_the_caller_asks_for_a_no_op_probe() {
    let (peer_grid, storage_rest_client) = pair().await;
    let hits = register_disk_info_recording(&peer_grid);
    let ctx = Ctx::background();

    let first = storage_rest_client.disk_info(&ctx, DiskInfoOptions::default()).await.unwrap();
    let second = storage_rest_client.disk_info(&ctx, DiskInfoOptions::default()).await.unwrap();
    let probe = storage_rest_client
        .disk_info(
            &ctx,
            DiskInfoOptions {
                no_op: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(
        (first.id.as_str(), second.id.as_str(), probe.id.as_str()),
        ("disk-x", "disk-x", "disk-x")
    );
    assert_eq!(
        *hits.lock().unwrap(),
        vec![false, true],
        "two cached reads are one request; the probe is its own"
    );
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disk_info_error_field_becomes_the_typed_error() {
    let (peer_grid, storage_rest_client) = pair().await;
    let text = StorageError::FaultyDisk.to_string();
    STORAGE_DISK_INFO_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(move |_| {
                (
                    DiskInfo {
                        error: text.clone(),
                        ..Default::default()
                    },
                    None,
                )
            }),
            &[DISK],
        )
        .unwrap();

    let err = storage_rest_client
        .disk_info(
            &Ctx::background(),
            DiskInfoOptions {
                no_op: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();

    assert!(has(&err, &StorageError::FaultyDisk), "{err:?}");
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_drive_is_online_while_the_grid_is_connected_and_a_missing_drive_after_it_dropped() {
    let (peer_grid, storage_rest_client) = pair().await;
    storage_rest_client.set_disk_id("d9");
    assert!(storage_rest_client.is_online_ws());
    assert_eq!(storage_rest_client.get_disk_id().unwrap(), "d9");

    peer_grid.managers[1].debug_msg(grid::DEBUG_SHUTDOWN, &[]);
    eventually("the grid link to drop", 20, || !storage_rest_client.is_online_ws()).await;

    assert!(has(&storage_rest_client.get_disk_id().unwrap_err(), &StorageError::DiskNotFound));
    let error = storage_rest_client
        .disk_info(&Ctx::background(), DiskInfoOptions::default())
        .await
        .unwrap_err();
    assert!(has(&error, &StorageError::DiskNotFound), "{error:?}");
    peer_grid.cleanup();
}
