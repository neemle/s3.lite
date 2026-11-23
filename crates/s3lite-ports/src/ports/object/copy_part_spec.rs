use crate::cmd::engine_vocab::RestoreRequestStatus;
use crate::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use crate::ports::locking::RWLocker;
use crate::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, HTTPRangeSpec, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use crate::admin_types;
use crate::s3_client::pkg::tags;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use crate::ports::object::copy_spec::CopySpec;

// CopyPartSpec describes a server side copy of a byte range into a part of a multipart upload.
pub struct CopyPartSpec<'a> {
    pub copy: CopySpec<'a>,
    pub upload_id: &'a str,
    pub part_id: i32,
    pub start_offset: i64,
    pub length: i64,
}
