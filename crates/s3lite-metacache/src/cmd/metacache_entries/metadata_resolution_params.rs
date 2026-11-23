use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_types::cmd::{
    FileInfo, FileInfoOpts, FileInfoRequest, FileInfoVersions, ObjectInfo, XlMetaV2,
    XlMetaV2ShallowVersion, XlMetaV2VersionHeader, get_file_info, get_file_info_versions,
    is_indexed_meta_v2, is_xl2_v1_format, merge_xlv2_versions, meta_data_pool_get,
    meta_data_pool_put,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::TIME_SENTINEL1970;
use crate::prelude::Result;
use std::sync::Arc;
use crate::cmd::support::bug_log_if;
use crate::host::MetacacheHost;
use s3lite_ctx::Ctx;
use crate::internal::bucket::versioning;
use s3lite_types::domain::types::typed_errors::RequestError;
use crate::domain::kernel::pathx;
use crate::pkg::console;
use futures::future::BoxFuture;
use tokio::sync::mpsc::{Receiver, Sender};

#[derive(Default)]
pub struct MetadataResolutionParams {
    pub dir_quorum: i32, // Number if disks needed for a directory to 'exist'.
    pub obj_quorum: i32, // Number of disks needed for an object to 'exist'.

    // An optimization request only an 'n' amount of versions from xl.meta
    // to avoid resolving all versions to figure out the latest 'version'
    // for ListObjects, ListObjectsV2
    pub requested_versions: i32,

    pub bucket: String, // Name of the bucket. Used for generating cached fileinfo.
    pub strict: bool,   // Versions must match exactly, including all metadata.

    // Reusable slice for resolution
    pub candidates: Vec<Vec<XlMetaV2ShallowVersion>>,
}
