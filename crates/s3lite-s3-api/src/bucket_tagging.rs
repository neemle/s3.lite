//! Bucket tagging: PutBucketTagging, GetBucketTagging and DeleteBucketTagging over the tagging document of the bucket
//! metadata, replicated to the other sites.
use crate::ctx::Cx;
use crate::errors::from_code;
use base64::Engine as _;
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_services::cmd::{bucketTaggingConfig, replLogIf};
use s3lite_services::admin_types::{SRBucketMeta, SRBucketMetaTypeTags};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags::{tagSet, Tag as StoredTag, Tags};
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::ErrMalformedXML;
use s3s::dto::{
    DeleteBucketTaggingInput, DeleteBucketTaggingOutput, GetBucketTaggingInput, GetBucketTaggingOutput,
    PutBucketTaggingInput, PutBucketTaggingOutput, Tag, Tagging,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_tagging(
    req: S3Request<PutBucketTaggingInput>,
) -> S3Result<S3Response<PutBucketTaggingOutput>> {
    let bucket = &req.input.bucket;
    let cx = Cx::of("PutBucketTagging", &req, bucket, "")?;
    // The bucket must exist before the caller learns whether it may tag it (the answer of the old handler).
    cx.objects.GetBucketInfo(&cx.ctx, bucket, BucketOptions::default()).await.map_err(|e| cx.fail(&e))?;
    cx.require(policy::PutBucketTaggingAction).await?;
    let tags = stored(&req.input.tagging)?;
    let data = s3lite_xmlio::marshal(&tags).map_err(|e| cx.fail(&e))?;
    let updated = cx.state.buckets.bucket_metadata_sys.Update(&cx.ctx, bucket, bucketTaggingConfig, data.clone()).await;
    let updated_at = updated.map_err(|e| cx.fail(&e))?;
    let config = base64::engine::general_purpose::STANDARD.encode(&data);
    replicate(&cx, bucket, Some(config), updated_at).await;
    Ok(S3Response::new(PutBucketTaggingOutput::default()))
}

/// The tags of the request as the metadata keeps them: at most 50, unique keys, valid keys and values.
fn stored(dto: &Tagging) -> S3Result<Tags> {
    let list = dto
        .tag_set
        .iter()
        .map(|t| StoredTag { Key: t.key.clone().unwrap_or_default(), Value: t.value.clone().unwrap_or_default() })
        .collect();
    let tags = Tags { TagSet: tagSet { Tags: list, isObject: false } };
    tags.validate().map_err(|_| from_code(ErrMalformedXML))?;
    Ok(tags)
}

async fn replicate(cx: &Cx, bucket: &str, tags: Option<String>, updated_at: Timestamp) {
    let meta = SRBucketMeta {
        Type: SRBucketMetaTypeTags.to_string(),
        Bucket: bucket.to_string(),
        Tags: tags,
        UpdatedAt: updated_at,
        ..Default::default()
    };
    replLogIf(&cx.ctx, cx.state.repl.site_replication_sys.BucketMetaHook(meta).await, &[]);
}

pub(crate) async fn get_bucket_tagging(
    req: S3Request<GetBucketTaggingInput>,
) -> S3Result<S3Response<GetBucketTaggingOutput>> {
    let cx = Cx::of("GetBucketTagging", &req, &req.input.bucket, "")?;
    let found = cx.state.buckets.bucket_metadata_sys.GetTaggingConfig(&req.input.bucket).await;
    let (config, _) = found.map_err(|e| cx.fail(&e))?;
    let tag_set = config
        .TagSet
        .Tags
        .iter()
        .map(|t| Tag { key: Some(t.Key.clone()), value: Some(t.Value.clone()) })
        .collect();
    Ok(S3Response::new(GetBucketTaggingOutput { tag_set }))
}

pub(crate) async fn delete_bucket_tagging(
    req: S3Request<DeleteBucketTaggingInput>,
) -> S3Result<S3Response<DeleteBucketTaggingOutput>> {
    let bucket = &req.input.bucket;
    let cx = Cx::of("DeleteBucketTagging", &req, bucket, "")?;
    let deleted = cx.state.buckets.bucket_metadata_sys.Delete(&cx.ctx, bucket, bucketTaggingConfig).await;
    let updated_at = deleted.map_err(|e| cx.fail(&e))?;
    replicate(&cx, bucket, None, updated_at).await;
    Ok(S3Response::new(DeleteBucketTaggingOutput::default()))
}
