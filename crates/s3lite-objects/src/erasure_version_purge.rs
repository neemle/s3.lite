//! PORT OF go-src/cmd/erasure-version-purge.go (87 lines)
#![warn(unused_must_use)]
use crate::erasure::ErasureObjects;
use s3lite_erasure::cmd::{VersionSource, read_all_file_info};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::cmd::InsufficientWriteQuorum;
use s3lite_types::cmd::storage_errors::StorageError;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_service_core::prelude::{Error, Result};
use s3lite_ctx::Ctx;

impl ErasureObjects {
    // confirmVersionAbsent is a read-only proof for an already-missing purge.
    // Read quorum (or a synthesized NotFound) cannot acknowledge a write. Do not
    // delete here: unreadable minority copies may carry retention we cannot check.
    // The caller holds the object lock. This function never heals or enqueues work.
    pub async fn confirm_version_absent(&self, ctx: &Ctx, bucket: &str, object: &str, version_id: &str) -> (bool, Option<Error>) {
        let er = self;
        let disks = er.get_disks();
        let (_, errs) = read_all_file_info(ctx, &disks, &VersionSource { origbucket: "", bucket: bucket, object: object, version_id: version_id, read_data: false, healing: false }).await;
        let mut absent = 0;
        for err in errs.iter().flatten() {
            if s3lite_errkit::has(err, &StorageError::FileNotFound) || s3lite_errkit::has(err, &StorageError::FileVersionNotFound) {
                absent += 1;
            }
        }
        if absent < disks.len() / 2 + 1 {
            return (false, Some(InsufficientWriteQuorum::default().into()));
        }
        (absent == disks.len(), None)
    }

    // checkPurgeAbsent schedules recovery explicitly, outside the read-only proof.
    pub async fn check_purge_absent(&self, ctx: &Ctx, bucket: &str, object: &str, version_id: &str) -> Result<()> {
        let er = self;
        let (all_absent, error) = er.confirm_version_absent(ctx, bucket, object, version_id).await;
        if !all_absent {
            er.add_partial(bucket, object, version_id);
        }
        error.map_or(Ok(()), Err)
    }
}

