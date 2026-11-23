use s3lite_time::Timestamp;
use crate::cmd::engine_vocab::{
    DeleteAllMatch, DeleteAllResult, ObjectLockState, ObjectMetaEncryptFn, ReplicaContentGuardFn,
    RestoreOwner, RestoreRequestStatus, SRBucketDeleteOp,
};
use crate::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::miscutil::{ItemOrErr, utc_now};
use s3lite_types::cmd::{
    BucketInfo, CompletePart, FileInfo, HTTPRangeSpec, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult,
    ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_types::cmd::restore_attempt::RestoreAttempt;
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::ilm::{LcAuditEvent, RestoreObjectRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::replication::{
    REPLICATION_STATUS, ReplicateDecision, ReplicationState, VersionPurgeStatusType,
    replication_statuses_map, version_purge_statuses_map,
};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use async_trait::async_trait;
use futures::future::BoxFuture;
use crate::internal::bucket::replication;
use crate::internal::hash;
use crate::admin_types;
use crate::s3_client::pkg::{encrypt, tags};
use s3lite_ctx::Ctx;
use crate::ports::locking::RWLocker;
use s3lite_types::cmd::bucket_options::BucketOptions;
use crate::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use crate::cmd::object_api_interface::eval_metadata_fn::EvalMetadataFn;
use crate::cmd::object_api_interface::object_options::ObjectOptions;
use crate::cmd::object_api_interface::get_object_target::GetObjectTarget;

// evalMetadataFnSync adapts a purely synchronous metadata evaluation (no awaits needed) to an EvalMetadataFn.
pub fn eval_metadata_fn_sync<F>(f: F) -> EvalMetadataFn
where
    F: Fn(&mut ObjectInfo, Option<Error>) -> (ReplicateDecision, Option<Error>) + Send + Sync + 'static,
{
    let f = Arc::new(f);
    Arc::new(move |mut oi: ObjectInfo, err: Option<Error>| -> BoxFuture<'static, (ObjectInfo, ReplicateDecision, Option<Error>)> {
        let f = f.clone();
        Box::pin(async move {
            let (dsc, new_error) = f(&mut oi, err);
            (oi, dsc, new_error)
        })
    })
}

pub async fn get_object(ctx: &Ctx, api: &dyn ObjectLayer, target: GetObjectTarget<'_>, writer: &mut (dyn tokio::io::AsyncWrite + Unpin + Send), options: ObjectOptions) -> Result<()> {
    let GetObjectTarget { bucket, object, start_offset, length, etag } = target;
    let mut header = ::http::HeaderMap::new();
    if !etag.is_empty()
        && let Ok(header_value) = ::http::HeaderValue::from_str(etag)
    {
        header.insert(::http::header::ETAG, header_value);
    }
    let range = Some(HTTPRangeSpec { start: start_offset, end: start_offset + length, ..Default::default() });

    let mut reader = api.get_object_n_info(ctx, ObjectRef::new(bucket, object), ReadRequest { rs: range, headers: header }, options).await?;
    // defer reader.Close()
    let mut buffer = vec![0u8; 32 * 1024];
    let res: Result<()> = loop {
        match tokio::io::AsyncReadExt::read(&mut reader, &mut buffer).await {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(error) = tokio::io::AsyncWriteExt::write_all(&mut *writer, &buffer[..n]).await {
                    break Err(error.into());
                }
            }
            Err(error) => break Err(error.into()),
        }
    };
    let _ = reader.close();
    res
}
