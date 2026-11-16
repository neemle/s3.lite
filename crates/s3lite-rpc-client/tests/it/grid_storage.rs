//! `storageRESTClient` over the grid: two in-process managers over real TCP + websocket, the fake drive is a typed
//! handler registered on the far manager under the drive's sub-route.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, RemoteErr, SetupTestGrid, TestGrid};
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::{DiskInfo, DiskInfoOptions, ReadAllHandlerParams, StorageError, VolInfo};
use std::sync::{Arc, Mutex};

const DISK: &str = "/data/disk1";

/// A two node grid; the client under test lives on node 0 and talks to the drive "on" node 1.
async fn pair() -> (TestGrid, storageRESTClient) {
    env();
    let g = SetupTestGrid(2).await.unwrap();
    let ep = s3lite_types::cmd::NewEndpoint(&format!("{}{DISK}", g.Hosts[1])).unwrap();
    let c = newStorageRESTClient(ep, false, &g.Managers[0], rpc_host()).unwrap();
    g.Managers[0]
        .Connection(&g.Hosts[1])
        .unwrap()
        .WaitForConnect(Ctx::background())
        .await
        .unwrap();
    (g, c)
}

fn has(err: &anyhow::Error, want: &StorageError) -> bool {
    s3lite_errkit::find::<_, StorageError>(&err) == Some(want)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stat_vol_sends_the_disk_id_and_volume_and_returns_the_answer() {
    let (g, c) = pair().await;
    c.SetDiskID("disk-7");
    let got: Arc<Mutex<Option<(String, String)>>> = Arc::new(Mutex::new(None));
    let seen = got.clone();
    storageStatVolRPC
        .Register(
            &g.Managers[1],
            Arc::new(move |mss: &mut grid::MSS| {
                *seen.lock().unwrap() = Some((mss.Get(storageRESTDiskID), mss.Get(storageRESTVolume)));
                (
                    VolInfo {
                        Name: "vol1".into(),
                        ..Default::default()
                    },
                    None,
                )
            }),
            &[DISK],
        )
        .unwrap();

    let vi = c.StatVol(&Ctx::background(), "vol1".into()).await.unwrap();

    assert_eq!(vi.Name, "vol1");
    assert_eq!(
        got.lock().unwrap().clone(),
        Some(("disk-7".to_string(), "vol1".to_string()))
    );
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_error_text_comes_back_as_the_typed_storage_error() {
    let (g, c) = pair().await;
    let text = StorageError::VolumeNotFound.to_string();
    storageStatVolRPC
        .Register(
            &g.Managers[1],
            Arc::new(move |_| (VolInfo::default(), Some(RemoteErr(text.clone())))),
            &[DISK],
        )
        .unwrap();

    let err = c.StatVol(&Ctx::background(), "nope".into()).await.unwrap_err();

    assert!(has(&err, &StorageError::VolumeNotFound), "{err:?}");
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_without_the_handler_answers_invalid_handler_and_stays_untyped() {
    let (g, c) = pair().await;

    let err = c.StatVol(&Ctx::background(), "vol".into()).await.unwrap_err();

    // The grid server names the missing sub-route handler; only the whole-connection "unknown mux handler" text is
    // mapped to InconsistentDisk (see errors.rs), this one is passed through as the caller's error.
    assert!(err.to_string().contains("Invalid Handler for type"), "{err}");
    assert!(s3lite_errkit::find::<_, StorageError>(&err).is_none(), "{err:?}");
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn read_all_returns_the_bytes_of_the_handler_and_sends_volume_and_path() {
    let (g, c) = pair().await;
    c.SetDiskID("d1");
    let got: Arc<Mutex<Option<ReadAllHandlerParams>>> = Arc::new(Mutex::new(None));
    let seen = got.clone();
    storageReadAllRPC
        .Register(
            &g.Managers[1],
            Arc::new(move |p: &mut ReadAllHandlerParams| {
                *seen.lock().unwrap() = Some(p.clone());
                (grid::Bytes(Some(b"file-content".to_vec())), None)
            }),
            &[DISK],
        )
        .unwrap();

    let data = c
        .ReadAll(&Ctx::background(), "vol".into(), "dir/xl.meta".into())
        .await
        .unwrap();

    assert_eq!(data, b"file-content");
    let p = got.lock().unwrap().clone().expect("the handler ran");
    assert_eq!(
        (p.DiskID.as_str(), p.Volume.as_str(), p.FilePath.as_str()),
        ("d1", "vol", "dir/xl.meta")
    );
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disk_info_is_cached_for_a_second_unless_the_caller_asks_for_a_no_op_probe() {
    let (g, c) = pair().await;
    let hits = Arc::new(Mutex::new(Vec::<bool>::new()));
    let seen = hits.clone();
    storageDiskInfoRPC
        .Register(
            &g.Managers[1],
            Arc::new(move |o: &mut DiskInfoOptions| {
                seen.lock().unwrap().push(o.NoOp);
                (
                    DiskInfo {
                        ID: "disk-x".into(),
                        ..Default::default()
                    },
                    None,
                )
            }),
            &[DISK],
        )
        .unwrap();
    let ctx = Ctx::background();

    let first = c.DiskInfo(&ctx, DiskInfoOptions::default()).await.unwrap();
    let second = c.DiskInfo(&ctx, DiskInfoOptions::default()).await.unwrap();
    let probe = c
        .DiskInfo(
            &ctx,
            DiskInfoOptions {
                NoOp: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(
        (first.ID.as_str(), second.ID.as_str(), probe.ID.as_str()),
        ("disk-x", "disk-x", "disk-x")
    );
    assert_eq!(
        *hits.lock().unwrap(),
        vec![false, true],
        "two cached reads are one request; the probe is its own"
    );
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disk_info_error_field_becomes_the_typed_error() {
    let (g, c) = pair().await;
    let text = StorageError::FaultyDisk.to_string();
    storageDiskInfoRPC
        .Register(
            &g.Managers[1],
            Arc::new(move |_| {
                (
                    DiskInfo {
                        Error: text.clone(),
                        ..Default::default()
                    },
                    None,
                )
            }),
            &[DISK],
        )
        .unwrap();

    let err = c
        .DiskInfo(
            &Ctx::background(),
            DiskInfoOptions {
                NoOp: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();

    assert!(has(&err, &StorageError::FaultyDisk), "{err:?}");
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_drive_is_online_while_the_grid_is_connected_and_a_missing_drive_after_it_dropped() {
    let (g, c) = pair().await;
    c.SetDiskID("d9");
    assert!(c.IsOnlineWS());
    assert_eq!(c.GetDiskID().unwrap(), "d9");

    g.Managers[1].debugMsg(grid::debugShutdown, &[]);
    eventually("the grid link to drop", 20, || !c.IsOnlineWS()).await;

    assert!(has(&c.GetDiskID().unwrap_err(), &StorageError::DiskNotFound));
    let err = c
        .DiskInfo(&Ctx::background(), DiskInfoOptions::default())
        .await
        .unwrap_err();
    assert!(has(&err, &StorageError::DiskNotFound), "{err:?}");
    g.Cleanup();
}
