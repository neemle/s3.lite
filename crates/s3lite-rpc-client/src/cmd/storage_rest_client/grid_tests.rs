use super::rest_tests::{drive, DISK_ID, OBJECT, VOLUME};
use super::*;
use crate::internal::{grid, rest};
use crate::rpc_test_support::{endpoint, health_transport, ok, GridPair, RestFixture, TestHost, DRIVE};
use s3lite_ports::ports::storage::{DeleteVersionOpts, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc};
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::*;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;

fn grid_drive(pair: &GridPair) -> StorageRESTClient {
    drive(pair, Arc::new(RestFixture(|request: rest::HttpRequest| panic!("unexpected REST request to {}", request.url))))
}

fn path() -> StoragePath {
    StoragePath::new(VOLUME, OBJECT)
}

fn movement() -> RenameMove {
    RenameMove { src: StoragePath::new("staging", "incoming"), dst: path() }
}

fn remote_error(error: StorageError) -> Option<grid::RemoteErr> {
    Some(grid::RemoteErr(error.to_string()))
}

fn endpoint_string() -> String {
    crate::rpc_test_support::endpoint().string()
}

fn register_grid_reads(pair: &GridPair) {
    STORAGE_STAT_VOL_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_value(STORAGE_REST_DISK_ID), DISK_ID);
        let name = request.get_value(STORAGE_REST_VOLUME);
        if name != VOLUME {
            return (VolInfo::default(), remote_error(StorageError::VolumeNotFound));
        }
        ok(VolInfo { name, ..Default::default() })
    }), &[DRIVE]).unwrap();
    STORAGE_READ_ALL_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!((request.disk_id.as_str(), request.volume.as_str()), (DISK_ID, VOLUME));
        if request.file_path != OBJECT {
            return (grid::new_bytes(), remote_error(StorageError::FileNotFound));
        }
        ok(grid::new_bytes_with(b"archived report".to_vec()))
    }), &[DRIVE]).unwrap();
    STORAGE_READ_VERSION_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_value(STORAGE_REST_VERSION_ID), "revision-2");
        assert_eq!(request.get_value(STORAGE_REST_DISK_ID), DISK_ID);
        ok(FileInfo { name: request.get_value(STORAGE_REST_FILE_PATH), size: 15, ..Default::default() })
    }), &[DRIVE]).unwrap();
    STORAGE_READ_XLRPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_value(STORAGE_REST_FILE_PATH), OBJECT);
        ok(RawFileInfo { buf: Some(b"grid metadata".to_vec()) })
    }), &[DRIVE]).unwrap();
}

fn register_metadata_edits(pair: &GridPair) {
    for (handler, original_volume) in [(&*STORAGE_WRITE_METADATA_RPC, "staging"), (&*STORAGE_UPDATE_METADATA_RPC, "")] {
        handler.register_handler(&pair.peer, Arc::new(move |request| {
            assert_eq!(request.disk_id, DISK_ID);
            assert_eq!(request.orig_volume, original_volume);
            assert_eq!(request.fi.version_id, "revision-2");
            assert_eq!((request.volume.as_str(), request.file_path.as_str()), (VOLUME, OBJECT));
            ok(grid::new_no_payload())
        }), &[DRIVE]).unwrap();
    }
    STORAGE_DELETE_VERSION_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert!(request.force_del_marker);
        assert_eq!(request.fi.version_id, "revision-2");
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
    STORAGE_WRITE_ALL_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.file_path, OBJECT);
        assert_eq!(request.buf, b"small file");
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
    STORAGE_DELETE_FILE_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.file_path, OBJECT);
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
}

fn register_renames(pair: &GridPair) {
    STORAGE_RENAME_FILE_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.src_file_path, "incoming");
        assert_eq!(request.dst_file_path, OBJECT);
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
    STORAGE_RENAME_PART_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.meta, b"part metadata");
        assert_eq!(request.skip_parent, "daily");
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
    STORAGE_RENAME_DATA_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert!(request.fi.data.is_none());
        if request.dst_path != OBJECT {
            return (RenameDataResp::default(), remote_error(StorageError::FileNotFound));
        }
        ok(RenameDataResp { old_data_dir: "old-revision".into(), ..Default::default() })
    }), &[DRIVE]).unwrap();
    STORAGE_RENAME_DATA_INLINE_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.rename_data_handler_params.fi.data.as_deref(), Some(b"inline".as_slice()));
        ok(RenameDataResp { sign: vec![1, 2], ..Default::default() })
    }), &[DRIVE]).unwrap();
}

fn register_listing(pair: &GridPair) {
    for manager in [&pair.client, &pair.peer] {
        STORAGE_LIST_DIR_RPC.register(manager, Arc::new(|_, request, out| Box::pin(async move {
            assert_eq!(request.get_value(STORAGE_REST_DISK_ID), DISK_ID);
            if request.get_value(STORAGE_REST_DIR_PATH) != "daily" {
                return remote_error(StorageError::FileNotFound);
            }
            assert_eq!(request.get_value(STORAGE_REST_COUNT), "2");
            out.send(ListDirResult { entries: vec!["Monday".into(), "Tuesday".into()] }).await.unwrap();
            None
        })), &[DRIVE]).unwrap();
        STORAGE_CHECK_PARTS_RPC.register(manager, Arc::new(|_, request, out| Box::pin(async move {
            if request.file_path != OBJECT {
                return remote_error(StorageError::FileNotFound);
            }
            assert_eq!(request.disk_id, DISK_ID);
            out.send(CheckPartsResp { results: vec![0, 1] }).await.unwrap();
            None
        })), &[DRIVE]).unwrap();
    }
}

async fn check_scans(pair: &GridPair) {
    let client = grid_drive(pair);
    let port: &dyn StorageAPI = &client;
    let (send, mut receive) = mpsc::channel(1);
    let options = |updates| NSScannerOpts { updates, scan_mode: Default::default(), should_sleep: Box::new(|| false) };
    let cache = |name: &str| {
        let mut cache = DataUsageCache::default();
        cache.info.name = name.into();
        cache
    };
    let complete = port.ns_scanner(&pair.ctx, cache(VOLUME), options(Some(send))).await.unwrap();
    assert_eq!(complete.info.next_cycle, 1);
    assert_eq!(receive.recv().await.unwrap().size, 17);
    let error = port.ns_scanner(&pair.ctx, cache("interrupted-scan"), options(None)).await.unwrap_err();
    assert_eq!(error.to_string(), "no final cache");
    assert!(port.ns_scanner(&pair.ctx, cache("missing"), options(None)).await.is_err());
}

mod drive_grid_tests;
