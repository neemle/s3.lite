use s3lite_rpc_proto::cmd::{
    NsScannerOptions, NsScannerResp,
};
use s3lite_types::cmd::{
    CheckPartsHandlerParams, CheckPartsResp, DeleteFileHandlerParams, DeleteVersionHandlerParams, DiskInfo, DiskInfoOptions,
    FileInfo, ListDirResult, MetadataHandlerParams, RawFileInfo,
    ReadAllHandlerParams, RenameDataHandlerParams,
    RenameDataInlineHandlerParams, RenameDataResp, RenameFileHandlerParams,
    RenamePartHandlerParams, VolInfo, WriteAllHandlerParams,
    new_rename_data_inline_handler_params,
};
use std::sync::{Arc, LazyLock};
use crate::internal::grid;

pub static STORAGE_CHECK_PARTS_RPC: LazyLock<grid::StreamTypeHandler<CheckPartsHandlerParams, CheckPartsResp>> = LazyLock::new(|| {
    grid::new_stream::<CheckPartsHandlerParams, CheckPartsResp>(grid::HANDLER_CHECK_PARTS3, Arc::new(CheckPartsHandlerParams::default), Arc::new(CheckPartsResp::default))
});

pub static STORAGE_DELETE_FILE_RPC: LazyLock<grid::SingleHandler<DeleteFileHandlerParams, grid::NoPayload>> = LazyLock::new(|| {
    grid::new_single_handler::<DeleteFileHandlerParams, grid::NoPayload>(grid::HANDLER_DELETE_FILE, Arc::new(DeleteFileHandlerParams::default), Arc::new(grid::new_no_payload))
        .allow_call_request_pool(true)
});

pub static STORAGE_DELETE_VERSION_RPC: LazyLock<grid::SingleHandler<DeleteVersionHandlerParams, grid::NoPayload>> = LazyLock::new(|| {
    grid::new_single_handler::<DeleteVersionHandlerParams, grid::NoPayload>(grid::HANDLER_DELETE_VERSION, Arc::new(DeleteVersionHandlerParams::default), Arc::new(grid::new_no_payload))
});

pub static STORAGE_DISK_INFO_RPC: LazyLock<grid::SingleHandler<DiskInfoOptions, DiskInfo>> = LazyLock::new(|| {
    grid::new_single_handler::<DiskInfoOptions, DiskInfo>(grid::HANDLER_DISK_INFO, Arc::new(DiskInfoOptions::default), Arc::new(DiskInfo::default))
        .with_shared_response()
        .allow_call_request_pool(true)
});

pub static STORAGE_NS_SCANNER_RPC: LazyLock<grid::StreamTypeHandler<NsScannerOptions, NsScannerResp>> = LazyLock::new(|| {
    grid::new_stream::<NsScannerOptions, NsScannerResp>(grid::HANDLER_NS_SCANNER, Arc::new(NsScannerOptions::default), Arc::new(NsScannerResp::default))
});

pub static STORAGE_READ_ALL_RPC: LazyLock<grid::SingleHandler<ReadAllHandlerParams, grid::Bytes>> = LazyLock::new(|| {
    grid::new_single_handler::<ReadAllHandlerParams, grid::Bytes>(grid::HANDLER_READ_ALL, Arc::new(ReadAllHandlerParams::default), Arc::new(grid::new_bytes)).allow_call_request_pool(true)
});

pub static STORAGE_WRITE_ALL_RPC: LazyLock<grid::SingleHandler<WriteAllHandlerParams, grid::NoPayload>> = LazyLock::new(|| {
    grid::new_single_handler::<WriteAllHandlerParams, grid::NoPayload>(grid::HANDLER_WRITE_ALL, Arc::new(WriteAllHandlerParams::default), Arc::new(grid::new_no_payload))
});

pub static STORAGE_READ_VERSION_RPC: LazyLock<grid::SingleHandler<grid::MSS, FileInfo>> = LazyLock::new(|| {
    grid::new_single_handler::<grid::MSS, FileInfo>(grid::HANDLER_READ_VERSION, Arc::new(grid::new_mss), Arc::new(FileInfo::default))
});

pub static STORAGE_READ_XLRPC: LazyLock<grid::SingleHandler<grid::MSS, RawFileInfo>> = LazyLock::new(|| {
    grid::new_single_handler::<grid::MSS, RawFileInfo>(grid::HANDLER_READ_XL, Arc::new(grid::new_mss), Arc::new(RawFileInfo::default))
});

pub static STORAGE_RENAME_DATA_RPC: LazyLock<grid::SingleHandler<RenameDataHandlerParams, RenameDataResp>> = LazyLock::new(|| {
    grid::new_single_handler::<RenameDataHandlerParams, RenameDataResp>(grid::HANDLER_RENAME_DATA2, Arc::new(RenameDataHandlerParams::default), Arc::new(RenameDataResp::default))
});

pub static STORAGE_RENAME_DATA_INLINE_RPC: LazyLock<grid::SingleHandler<RenameDataInlineHandlerParams, RenameDataResp>> = LazyLock::new(|| {
    grid::new_single_handler::<RenameDataInlineHandlerParams, RenameDataResp>(
        grid::HANDLER_RENAME_DATA_INLINE,
        Arc::new(|| *new_rename_data_inline_handler_params()),
        Arc::new(RenameDataResp::default),
    )
    .allow_call_request_pool(false)
});

pub static STORAGE_RENAME_FILE_RPC: LazyLock<grid::SingleHandler<RenameFileHandlerParams, grid::NoPayload>> = LazyLock::new(|| {
    grid::new_single_handler::<RenameFileHandlerParams, grid::NoPayload>(grid::HANDLER_RENAME_FILE, Arc::new(RenameFileHandlerParams::default), Arc::new(grid::new_no_payload))
        .allow_call_request_pool(true)
});

pub static STORAGE_RENAME_PART_RPC: LazyLock<grid::SingleHandler<RenamePartHandlerParams, grid::NoPayload>> = LazyLock::new(|| {
    grid::new_single_handler::<RenamePartHandlerParams, grid::NoPayload>(grid::HANDLER_RENAME_PART, Arc::new(RenamePartHandlerParams::default), Arc::new(grid::new_no_payload))
});

pub static STORAGE_STAT_VOL_RPC: LazyLock<grid::SingleHandler<grid::MSS, VolInfo>> = LazyLock::new(|| {
    grid::new_single_handler::<grid::MSS, VolInfo>(grid::HANDLER_STAT_VOL, Arc::new(grid::new_mss), Arc::new(VolInfo::default))
});

pub static STORAGE_UPDATE_METADATA_RPC: LazyLock<grid::SingleHandler<MetadataHandlerParams, grid::NoPayload>> = LazyLock::new(|| {
    grid::new_single_handler::<MetadataHandlerParams, grid::NoPayload>(grid::HANDLER_UPDATE_METADATA, Arc::new(MetadataHandlerParams::default), Arc::new(grid::new_no_payload))
});

pub static STORAGE_WRITE_METADATA_RPC: LazyLock<grid::SingleHandler<MetadataHandlerParams, grid::NoPayload>> = LazyLock::new(|| {
    grid::new_single_handler::<MetadataHandlerParams, grid::NoPayload>(grid::HANDLER_WRITE_METADATA, Arc::new(MetadataHandlerParams::default), Arc::new(grid::new_no_payload))
});

pub static STORAGE_LIST_DIR_RPC: LazyLock<grid::StreamTypeHandler<grid::MSS, ListDirResult>> = LazyLock::new(|| {
    grid::new_stream::<grid::MSS, ListDirResult>(grid::HANDLER_LIST_DIR, Arc::new(grid::new_mss), Arc::new(ListDirResult::default)).with_out_capacity(1)
});

// Prefix of the answer of a grid server that has no handler for the request ("Invalid Handler for type: <id>").
pub(super) const INVALID_HANDLER: &str = "Invalid Handler";
