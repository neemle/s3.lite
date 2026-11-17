//! GetBucketVersioning / PutBucketVersioning: the versioning state of a bucket, kept in its metadata and replicated to the
//! other sites. Suspending versioning is refused where object locking, replication or site replication depend on it.
use crate::convert::non_empty;
use crate::ctx::Cx;
use crate::errors::{from_api, from_code};
use base64::Engine as _;
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_services::cmd::{bucketVersioningConfig, getReplicationConfig, replLogIf};
use s3lite_services::internal::bucket::versioning::Versioning;
use s3lite_services::admin_types::{SRBucketMeta, SRBucketMetaTypeVersionConfig};
use s3lite_types::reloc::api_errors::{APIError, ErrMalformedXML};
use s3s::dto::{
    BucketVersioningStatus, GetBucketVersioningInput, GetBucketVersioningOutput, PutBucketVersioningInput,
    PutBucketVersioningOutput, VersioningConfiguration,
};
use s3s::{S3Error, S3Request, S3Response, S3Result};

pub(crate) async fn get_bucket_versioning(
    req: S3Request<GetBucketVersioningInput>,
) -> S3Result<S3Response<GetBucketVersioningOutput>> {
    let bucket = &req.input.bucket;
    let cx = Cx::of("GetBucketVersioning", &req, bucket, "")?;
    cx.objects.GetBucketInfo(&cx.ctx, bucket, BucketOptions::default()).await.map_err(|e| cx.fail(&e))?;
    let config = cx.state.buckets.bucket_versioning_sys.Get(bucket).await.map_err(|e| cx.fail(&e))?;
    let status = non_empty(&config.Status).map(BucketVersioningStatus::from);
    Ok(S3Response::new(GetBucketVersioningOutput { status, ..Default::default() }))
}

pub(crate) async fn put_bucket_versioning(
    req: S3Request<PutBucketVersioningInput>,
) -> S3Result<S3Response<PutBucketVersioningOutput>> {
    let bucket = &req.input.bucket;
    let cx = Cx::of("PutBucketVersioning", &req, bucket, "")?;
    let wanted = parse(&req.input.versioning_configuration)?;
    guard(&cx, bucket, &wanted).await?;
    store(&cx, bucket, &wanted).await?;
    Ok(S3Response::new(PutBucketVersioningOutput::default()))
}

/// The configuration of the request: `Enabled` or `Suspended` (the MFA delete switch is not supported).
fn parse(dto: &VersioningConfiguration) -> S3Result<Versioning> {
    let status = dto.status.as_ref().map(|s| s.as_str().to_string()).unwrap_or_default();
    let wanted = Versioning { Status: status, ..Default::default() };
    wanted.Validate().map_err(|_| from_code(ErrMalformedXML))?;
    Ok(wanted)
}

fn invalid_state(description: &str) -> S3Error {
    from_api(APIError {
        Code: "InvalidBucketState".to_string(),
        Description: description.to_string(),
        HTTPStatusCode: 400,
        ..Default::default()
    })
}

/// Versioning cannot be suspended while site replication, an object lock configuration or a replication configuration
/// of the bucket depend on it.
async fn guard(cx: &Cx, bucket: &str, wanted: &Versioning) -> S3Result<()> {
    if cx.state.repl.site_replication_sys.isEnabled() && !wanted.Enabled() {
        return Err(invalid_state("Cluster replication is enabled on this site, versioning cannot be suspended on bucket."));
    }
    let lock = cx.state.buckets.bucket_object_lock_sys.Get(bucket).await.unwrap_or_default();
    if lock.LockEnabled && wanted.Suspended() {
        return Err(invalid_state("An Object Lock configuration is present on this bucket, versioning cannot be suspended."));
    }
    let replicated = matches!(getReplicationConfig(&cx.state.buckets, &cx.ctx, bucket).await, Ok(Some(_)));
    if replicated && wanted.Suspended() {
        return Err(invalid_state("A replication configuration is present on this bucket, bucket wide versioning cannot be suspended."));
    }
    Ok(())
}

/// The new state goes into the bucket metadata and (as base64 XML) to the other sites.
async fn store(cx: &Cx, bucket: &str, wanted: &Versioning) -> S3Result<()> {
    let data = s3lite_xmlio::marshal(wanted).map_err(|e| cx.fail(&e))?;
    let buckets = &cx.state.buckets.bucket_metadata_sys;
    let (result, err) = buckets.updateAndParseMetadata(&cx.ctx, bucket, bucketVersioningConfig, data, false, false, None).await;
    if let Some(err) = err {
        return Err(cx.fail(&err));
    }
    let config = base64::engine::general_purpose::STANDARD.encode(&result.meta.VersioningConfigXML);
    let meta = SRBucketMeta {
        Type: SRBucketMetaTypeVersionConfig.to_string(),
        Bucket: bucket.to_string(),
        Versioning: Some(config),
        UpdatedAt: result.updatedAt,
        ..Default::default()
    };
    replLogIf(&cx.ctx, cx.state.repl.site_replication_sys.BucketMetaHook(meta).await, &[]);
    Ok(())
}
