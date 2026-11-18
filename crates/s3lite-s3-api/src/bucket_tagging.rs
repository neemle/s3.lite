//! Bucket tagging: PutBucketTagging, GetBucketTagging and DeleteBucketTagging over the tagging document of the bucket
//! metadata, replicated to the other sites.
use crate::ctx::Cx;
use crate::errors::from_code;
use base64::Engine as _;
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_services::cmd::{BUCKET_TAGGING_CONFIG, repl_log_if};
use s3lite_services::admin_types::{SRBucketMeta, SR_BUCKET_META_TYPE_TAGS};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags::{TagSet, Tag as StoredTag, Tags};
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::ERR_MALFORMED_XML;
use s3s::dto::{
    DeleteBucketTaggingInput, DeleteBucketTaggingOutput, GetBucketTaggingInput, GetBucketTaggingOutput,
    PutBucketTaggingInput, PutBucketTaggingOutput, Tag, Tagging,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_tagging(
    request: S3Request<PutBucketTaggingInput>,
) -> S3Result<S3Response<PutBucketTaggingOutput>> {
    let bucket = &request.input.bucket;
    let context = Cx::of("PutBucketTagging", &request, bucket, "")?;
    // The bucket must exist before the caller learns whether it may tag it (the answer of the old handler).
    context.objects.get_bucket_info(&context.ctx, bucket, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    context.require(policy::PUT_BUCKET_TAGGING_ACTION).await?;
    let tags = stored(&request.input.tagging)?;
    let data = s3lite_xmlio::marshal(&tags).map_err(|error| context.fail(&error))?;
    let updated = context.state.buckets.bucket_metadata_sys.update(&context.ctx, bucket, BUCKET_TAGGING_CONFIG, data.clone()).await;
    let updated_at = updated.map_err(|error| context.fail(&error))?;
    let config = base64::engine::general_purpose::STANDARD.encode(&data);
    replicate(&context, bucket, Some(config), updated_at).await;
    Ok(S3Response::new(PutBucketTaggingOutput::default()))
}

/// The tags of the request as the metadata keeps them: at most 50, unique keys, valid keys and values.
fn stored(dto: &Tagging) -> S3Result<Tags> {
    let list = dto
        .tag_set
        .iter()
        .map(|tag| StoredTag { key: tag.key.clone().unwrap_or_default(), value: tag.value.clone().unwrap_or_default() })
        .collect();
    let tags = Tags { tag_set: TagSet { tags: list, is_object: false } };
    tags.validate().map_err(|_| from_code(ERR_MALFORMED_XML))?;
    Ok(tags)
}

async fn replicate(context: &Cx, bucket: &str, tags: Option<String>, updated_at: Timestamp) {
    let metadata = SRBucketMeta {
        type_: SR_BUCKET_META_TYPE_TAGS.to_string(),
        bucket: bucket.to_string(),
        tags: tags,
        updated_at: updated_at,
        ..Default::default()
    };
    repl_log_if(&context.ctx, context.state.repl.site_replication_sys.bucket_meta_hook(metadata).await, &[]);
}

pub(crate) async fn get_bucket_tagging(
    request: S3Request<GetBucketTaggingInput>,
) -> S3Result<S3Response<GetBucketTaggingOutput>> {
    let context = Cx::of("GetBucketTagging", &request, &request.input.bucket, "")?;
    let found = context.state.buckets.bucket_metadata_sys.get_tagging_config(&request.input.bucket).await;
    let (config, _) = found.map_err(|error| context.fail(&error))?;
    let tag_set = config
        .tag_set
        .tags
        .iter()
        .map(|tag| Tag { key: Some(tag.key.clone()), value: Some(tag.value.clone()) })
        .collect();
    Ok(S3Response::new(GetBucketTaggingOutput { tag_set }))
}

pub(crate) async fn delete_bucket_tagging(
    request: S3Request<DeleteBucketTaggingInput>,
) -> S3Result<S3Response<DeleteBucketTaggingOutput>> {
    let bucket = &request.input.bucket;
    let context = Cx::of("DeleteBucketTagging", &request, bucket, "")?;
    let deleted = context.state.buckets.bucket_metadata_sys.delete(&context.ctx, bucket, BUCKET_TAGGING_CONFIG).await;
    let updated_at = deleted.map_err(|error| context.fail(&error))?;
    replicate(&context, bucket, None, updated_at).await;
    Ok(S3Response::new(DeleteBucketTaggingOutput::default()))
}
