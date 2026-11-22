//! Items lowered out of `cmd/bucket_lifecycle/part_04_impl_restore_object_request` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;
use anyhow::Result;
use s3lite_ctx::Ctx;

/// `validate` asks the object layer (a port above `s3lite-types`) whether the output bucket exists, so it is an extension
/// of `RestoreObjectRequest`, which lives in `s3lite-types`.
#[async_trait::async_trait]
pub trait RestoreObjectRequestValidate {
    /// validate a RestoreObjectRequest as per AWS S3 spec https://docs.aws.amazon.com/AmazonS3/latest/API/API_RestoreObject.html
    async fn validate(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()>;
}
