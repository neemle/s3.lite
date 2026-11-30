use s3lite_grid::internal::grid;
use s3lite_ports::cmd::storage_interface::StorageAPI;
use s3lite_ports::ports::storage::{DeleteVersionOpts, RenameMove, StoragePath, VersionLoc};
use s3lite_types::cmd::{
    DeleteFileHandlerParams, DeleteOptions, DeleteVersionHandlerParams, FileInfo, MetadataHandlerParams, RawFileInfo,
    ReadAllHandlerParams, RenameFileHandlerParams, RenamePartHandlerParams, StorageError, UpdateMetadataOpts,
    WriteAllHandlerParams,
};
use s3lite_types::reloc::xl_consts::ReadOptions;

use super::{GridPeer, storage_request};

fn sent<T: grid::RoundTripper>(bytes: &[u8]) -> T {
    let mut params = T::default();
    assert!(params.unmarshal_msg(bytes).unwrap().is_empty());
    params
}

#[tokio::test]
async fn metadata_only_reads_use_grid_and_keep_the_requested_version() {
    let mut peer = GridPeer::connect().await;
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let version_id = "86cf4f53-1d13-4e52-bdf2-2d951104e799";
    let version = FileInfo {
        name: "reports/q4.csv".into(),
        version_id: version_id.into(),
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.read_version(
            &peer.ctx,
            VersionLoc {
                origvolume: "catalog".into(),
                path: StoragePath::new("catalog", "reports/q4.csv"),
                version_id: version_id.into(),
            },
            ReadOptions {
                incl_free_versions: true,
                ..Default::default()
            },
        ),
        grid::HANDLER_READ_VERSION,
        Ok(version.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let fields: grid::MSS = sent(&request);
    assert_eq!(fields.get_value("vid"), version_id);
    assert_eq!(fields.get_value("fp"), "reports/q4.csv");
    assert_eq!(fields.get_value("incl-fv"), "true");
    assert_eq!(result.unwrap().version_id, version_id);

    let metadata = b"xl.meta without shard data".to_vec();
    let response = RawFileInfo {
        buf: Some(metadata.clone()),
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.read_xl(&peer.ctx, "catalog".into(), "reports/q4.csv".into(), false),
        grid::HANDLER_READ_XL,
        Ok(response.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let fields: grid::MSS = sent(&request);
    assert_eq!(fields.get_value("did"), "drive-b-id");
    assert_eq!(fields.get_value("vol"), "catalog");
    assert_eq!(result.unwrap().buf, Some(metadata));
}

#[tokio::test]
async fn config_file_read_and_write_preserve_binary_contents() {
    let mut peer = GridPeer::connect().await;
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let payload = b"pool-state\0\xff".to_vec();
    let name = "pool.bin";
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.write_all(&peer.ctx, ".s3lite.sys".into(), name.into(), payload.clone()),
        grid::HANDLER_WRITE_ALL,
        Ok(Vec::new()),
    )
    .await;
    result.unwrap();
    let fields: WriteAllHandlerParams = sent(&request);
    assert_eq!(fields.disk_id, "drive-b-id");
    assert_eq!(fields.file_path, name);
    assert_eq!(fields.buf, payload);

    let answer = grid::new_bytes_with(payload.clone()).marshal_msg(Vec::new()).unwrap();
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.read_all(&peer.ctx, ".s3lite.sys".into(), name.into()),
        grid::HANDLER_READ_ALL,
        Ok(answer),
    )
    .await;
    let fields: ReadAllHandlerParams = sent(&request);
    assert_eq!(fields.file_path, name);
    assert_eq!(result.unwrap(), payload);

    let (result, _) = storage_request(
        &mut peer.wire,
        storage.read_all(&peer.ctx, ".s3lite.sys".into(), name.into()),
        grid::HANDLER_READ_ALL,
        Err(StorageError::FileNotFound),
    )
    .await;
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::FileNotFound)
    );
}

#[tokio::test]
async fn metadata_write_and_update_keep_the_requested_version_and_route() {
    let mut peer = GridPeer::connect().await;
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let path = StoragePath::new("catalog", "reports/q4.csv");
    let fi = FileInfo {
        version_id: "e7476f8d-3969-486c-803b-ea8c4bcdb7f0".into(),
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.write_metadata(&peer.ctx, ".s3lite.sys".into(), path.clone(), fi.clone()),
        grid::HANDLER_WRITE_METADATA,
        Ok(Vec::new()),
    )
    .await;
    result.unwrap();
    let written: MetadataHandlerParams = sent(&request);
    assert_eq!(written.orig_volume, ".s3lite.sys");
    assert_eq!(written.volume, "catalog");
    assert_eq!(written.fi.version_id, fi.version_id);

    let (result, request) = storage_request(
        &mut peer.wire,
        storage.update_metadata(&peer.ctx, path, fi.clone(), UpdateMetadataOpts::default()),
        grid::HANDLER_UPDATE_METADATA,
        Err(StorageError::FileVersionNotFound),
    )
    .await;
    let updated: MetadataHandlerParams = sent(&request);
    assert_eq!(updated.file_path, written.file_path);
    assert_eq!(updated.fi.version_id, fi.version_id);
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::FileVersionNotFound)
    );
}

#[tokio::test]
async fn delete_distinguishes_normal_purges_immediate_cleanup_and_delete_markers() {
    let mut peer = GridPeer::connect().await;
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    for immediate in [false, true] {
        let target = if immediate { ".s3lite.sys" } else { "catalog" };
        let path = if immediate {
            "tmp/aborted-write"
        } else {
            "reports/retired.csv"
        };
        let options = DeleteOptions {
            immediate,
            ..Default::default()
        };
        let (result, request) = storage_request(
            &mut peer.wire,
            storage.delete(&peer.ctx, target.into(), path.into(), options),
            grid::HANDLER_DELETE_FILE,
            Ok(Vec::new()),
        )
        .await;
        result.unwrap();
        let params: DeleteFileHandlerParams = sent(&request);
        assert_eq!(params.volume, target);
        assert_eq!(params.file_path, path);
        assert_eq!(params.opts.immediate, immediate);
    }

    let marker = FileInfo {
        deleted: true,
        version_id: "472d23e3-50a2-46cc-b460-38491bab8e25".into(),
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.delete_version(
            &peer.ctx,
            StoragePath::new("catalog", "retired"),
            marker.clone(),
            DeleteVersionOpts {
                force_del_marker: true,
                opts: DeleteOptions::default(),
            },
        ),
        grid::HANDLER_DELETE_VERSION,
        Ok(Vec::new()),
    )
    .await;
    result.unwrap();
    let params: DeleteVersionHandlerParams = sent(&request);
    assert!(params.force_del_marker);
    assert!(params.fi.deleted);
    assert_eq!(params.fi.version_id, marker.version_id);
}

#[tokio::test]
async fn file_and_multipart_renames_carry_their_own_destinations() {
    let mut peer = GridPeer::connect().await;
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let mv = RenameMove {
        src: StoragePath::new(".s3lite.sys", "tmp/pool.bin"),
        dst: StoragePath::new(".s3lite.sys", "pool.bin"),
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.rename_file(&peer.ctx, mv),
        grid::HANDLER_RENAME_FILE,
        Ok(Vec::new()),
    )
    .await;
    result.unwrap();
    let params: RenameFileHandlerParams = sent(&request);
    assert_eq!(params.src_file_path, "tmp/pool.bin");
    assert_eq!(params.dst_file_path, "pool.bin");

    let mv = RenameMove {
        src: StoragePath::new(".s3lite.sys", "tmp/upload/part.3"),
        dst: StoragePath::new(".s3lite.sys", "multipart/upload/part.3"),
    };
    let metadata = b"part-3-meta".to_vec();
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.rename_part(&peer.ctx, mv, metadata.clone(), "multipart/upload".into()),
        grid::HANDLER_RENAME_PART,
        Ok(Vec::new()),
    )
    .await;
    result.unwrap();
    let params: RenamePartHandlerParams = sent(&request);
    assert_eq!(params.dst_file_path, "multipart/upload/part.3");
    assert_eq!(params.skip_parent, "multipart/upload");
    assert_eq!(params.meta, metadata);
}
