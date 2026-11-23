//! The msgp codecs of the wire types: every codec encodes, decodes to the same bytes, leaves what follows its value,
//! rejects every strict prefix of its encoding, and the map codecs skip fields they do not know.

use crate::codec_tests::part_info::delete_options;
use crate::codec_tests::part_info::erasure;
use crate::codec_tests::part_info::file_info;
use crate::codec_tests::part_info::moment;
use crate::codec_tests::part_info::part;
use crate::codec_tests::part_info::text;


mod part_info;
mod object_api_codecs;

use crate::cmd::storage_datatypes::{BaseOptions, CheckPartsHandlerParams, CheckPartsResp, DeleteBulkReq, DeleteFileHandlerParams, DeleteOptions, DeleteVersionHandlerParams, DeleteVersionsErrsResp, DiskInfo, DiskInfoOptions, DiskMetrics, FileInfo, FileInfoVersions, FilesInfo, ListDirResult, LocalDiskIDs, MetadataHandlerParams, RawFileInfo, ReadAllHandlerParams, ReadPartsReq, ReadPartsResp, RenameDataHandlerParams, RenameDataInlineHandlerParams, RenameDataResp, RenameFileHandlerParams, RenameOptions, RenamePartHandlerParams, UpdateMetadataOpts, VolInfo, WriteAllHandlerParams};
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo};
use crate::domain::types::batch_job_common_types::{
    BatchJobKV, BatchJobNotification, BatchJobRetry, BatchJobSize, BatchJobSizeFilter,
    BatchJobSnowball,
};
use crate::domain::types::last_minute::{AccElem, LastMinuteHistogram, LastMinuteLatency};
use crate::codec_check_tests::codec;
use std::collections::HashMap;

codec!(acc_elem, AccElem, AccElem { total: 5, size: 6, n: 7 });

codec!(last_minute_latency, LastMinuteLatency, {
    let mut latency = LastMinuteLatency::default();
    latency.totals[3] = AccElem { total: 1, size: 2, n: 3 };
    latency.last_sec = 99;
    latency
});

codec!(last_minute_histogram, LastMinuteHistogram, LastMinuteHistogram::default());

codec!(batch_job_kv, BatchJobKV, BatchJobKV { key: "k".into(), value: "v".into(), ..Default::default() });

codec!(batch_job_notification, BatchJobNotification, BatchJobNotification { endpoint: "e".into(), token: "t".into(), ..Default::default() });

codec!(batch_job_retry, BatchJobRetry, BatchJobRetry { attempts: 3, delay: 1_000_000_000, ..Default::default() });

codec!(batch_job_snowball_set, BatchJobSnowball, BatchJobSnowball {
    disable: Some(true),
    batch: Some(10),
    in_memory: Some(false),
    compress: Some(true),
    smaller_than: Some("64MiB".into()),
    skip_errs: Some(false),
    ..Default::default()
});

codec!(batch_job_snowball_unset, BatchJobSnowball, BatchJobSnowball::default());

codec!(batch_job_size, BatchJobSize, BatchJobSize(4096), encode_msg);

codec!(batch_job_size_filter, BatchJobSizeFilter, BatchJobSizeFilter { upper_bound: BatchJobSize(1), lower_bound: BatchJobSize(2), ..Default::default() });

codec!(file_info_full, FileInfo, file_info());

codec!(file_info_empty, FileInfo, FileInfo::default());

codec!(object_part_info, ObjectPartInfo, part());

codec!(object_part_info_empty, ObjectPartInfo, ObjectPartInfo::default());

codec!(erasure_info, ErasureInfo, erasure());

codec!(base_options, BaseOptions, BaseOptions::default());

codec!(check_parts_handler_params, CheckPartsHandlerParams, CheckPartsHandlerParams { disk_id: text("d"), volume: text("v"), file_path: text("p"), fi: file_info() });

codec!(check_parts_resp, CheckPartsResp, CheckPartsResp { results: vec![1, 2] });

codec!(delete_bulk_req, DeleteBulkReq, DeleteBulkReq { paths: vec![text("a"), text("b")] });

codec!(delete_file_handler_params, DeleteFileHandlerParams, DeleteFileHandlerParams { disk_id: text("d"), volume: text("v"), file_path: text("p"), opts: delete_options() });

codec!(delete_options_set, DeleteOptions, delete_options());

codec!(delete_version_handler_params, DeleteVersionHandlerParams, DeleteVersionHandlerParams {
    disk_id: text("d"),
    volume: text("v"),
    file_path: text("p"),
    force_del_marker: true,
    opts: delete_options(),
    fi: file_info(),
});

codec!(delete_versions_errs_resp, DeleteVersionsErrsResp, DeleteVersionsErrsResp { errs: vec![text("e"), text("")] });

codec!(disk_info, DiskInfo, DiskInfo {
    total: 1,
    free: 2,
    used: 3,
    used_inodes: 4,
    free_inodes: 5,
    major: 6,
    minor: 7,
    nr_requests: 8,
    fs_type: text("xfs"),
    root_disk: true,
    healing: true,
    scanning: true,
    endpoint: text("http://n/d"),
    mount_path: text("/d"),
    id: text("id"),
    rotational: true,
    metrics: DiskMetrics {
        last_minute: HashMap::from([(text("PUT"), Default::default())]),
        api_calls: HashMap::from([(text("PUT"), 3)]),
        total_waiting: 1,
        total_errors_availability: 2,
        total_errors_timeout: 3,
        total_writes: 4,
        total_deletes: 5,
    },
    error: text("disk error"),
});

codec!(disk_info_empty, DiskInfo, DiskInfo::default());

codec!(disk_info_options, DiskInfoOptions, DiskInfoOptions { disk_id: text("d"), metrics: true, no_op: true });

codec!(file_info_versions, FileInfoVersions, FileInfoVersions {
    volume: text("v"),
    name: text("n"),
    latest_mod_time: moment(),
    versions: vec![file_info()],
    free_versions: vec![file_info()],
});

codec!(files_info, FilesInfo, FilesInfo { files: vec![file_info()], is_truncated: true });

codec!(list_dir_result, ListDirResult, ListDirResult { entries: vec![text("a/"), text("b")] });

codec!(local_disk_ids, LocalDiskIDs, LocalDiskIDs { i_ds: vec![text("id")] });

codec!(metadata_handler_params, MetadataHandlerParams, MetadataHandlerParams {
    disk_id: text("d"),
    volume: text("v"),
    orig_volume: text("o"),
    file_path: text("p"),
    update_opts: UpdateMetadataOpts { no_persistence: true },
    fi: file_info(),
});

codec!(raw_file_info_set, RawFileInfo, RawFileInfo { buf: Some(vec![1, 2]) });

codec!(raw_file_info_unset, RawFileInfo, RawFileInfo::default());

codec!(read_all_handler_params, ReadAllHandlerParams, ReadAllHandlerParams { disk_id: text("d"), volume: text("v"), file_path: text("p") });

codec!(read_parts_req, ReadPartsReq, ReadPartsReq { paths: vec![text("a")] });

codec!(read_parts_resp, ReadPartsResp, ReadPartsResp { infos: vec![Some(Box::new(part())), None] });

codec!(rename_data_handler_params, RenameDataHandlerParams, RenameDataHandlerParams {
    disk_id: text("d"),
    src_volume: text("sv"),
    src_path: text("sp"),
    dst_volume: text("dv"),
    dst_path: text("dp"),
    fi: file_info(),
    opts: RenameOptions::default(),
});

codec!(rename_data_inline_handler_params, RenameDataInlineHandlerParams, RenameDataInlineHandlerParams {
    rename_data_handler_params: RenameDataHandlerParams { disk_id: text("d"), fi: file_info(), ..Default::default() },
});

codec!(rename_data_resp, RenameDataResp, RenameDataResp { sign: vec![1, 2], old_data_dir: text("old") });

codec!(rename_file_handler_params, RenameFileHandlerParams, RenameFileHandlerParams {
    disk_id: text("d"),
    src_volume: text("sv"),
    src_file_path: text("sp"),
    dst_volume: text("dv"),
    dst_file_path: text("dp"),
});

codec!(rename_options, RenameOptions, RenameOptions::default());

codec!(rename_part_handler_params, RenamePartHandlerParams, RenamePartHandlerParams {
    disk_id: text("d"),
    src_volume: text("sv"),
    src_file_path: text("sp"),
    dst_volume: text("dv"),
    dst_file_path: text("dp"),
    meta: vec![1],
    skip_parent: text("skip"),
});

codec!(update_metadata_opts, UpdateMetadataOpts, UpdateMetadataOpts { no_persistence: true });

codec!(vol_info, VolInfo, VolInfo { name: text("vol"), created: moment(), count: 2, deleted: moment() });

codec!(write_all_handler_params, WriteAllHandlerParams, WriteAllHandlerParams { disk_id: text("d"), volume: text("v"), file_path: text("p"), buf: vec![1, 2, 3] });
