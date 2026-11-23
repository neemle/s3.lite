use async_trait::async_trait;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries, buckets,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::Arc;
use s3lite_types::cmd::BucketOptions;
use anyhow::Error;
use s3lite_types::cmd::NotImplemented;
use s3lite_ports::cmd::ObjectOptions;
use crate::cmd::ReqHead;
use s3lite_types::reloc::ilm::RestoreObjectRequest;
use crate::cmd::RestoreObjectRequestValidate;
use anyhow::Result;
use s3lite_types::reloc::ilm::SELECT_RESTORE_REQUEST;
use s3lite_types::reloc::ilm::SelectParameters;
use anyhow::anyhow;
use crate::cmd::s3_log_if;
use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;

pub use s3lite_types::reloc::ilm::{RestoreObjStatus, ongoing_restore_obj, completed_restore_obj, parse_restore_obj_status, is_restored_object_on_disk};


#[async_trait::async_trait]
impl RestoreObjectRequestValidate for RestoreObjectRequest {
    async fn validate(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        if self.type_ != SELECT_RESTORE_REQUEST && !SelectParameters::is_blank(&self.select_parameters) {
            return Err(anyhow!("Select parameters can only be specified with SELECT request type"));
        }
        if self.type_ == SELECT_RESTORE_REQUEST && SelectParameters::is_blank(&self.select_parameters) {
            return Err(anyhow!("SELECT restore request requires select parameters to be specified"));
        }

        if self.type_ != SELECT_RESTORE_REQUEST && !self.output_location.is_blank() {
            return Err(anyhow!("OutputLocation required only for SELECT request type"));
        }
        if self.type_ == SELECT_RESTORE_REQUEST && self.output_location.is_blank() {
            return Err(anyhow!("OutputLocation required for SELECT requests"));
        }

        if self.days != 0 && self.type_ == SELECT_RESTORE_REQUEST {
            return Err(anyhow!("Days cannot be specified with SELECT restore request"));
        }
        if self.days == 0 && self.type_ != SELECT_RESTORE_REQUEST {
            return Err(anyhow!("restoration days should be at least 1"));
        }
        // Check if bucket exists.
        if !self.output_location.is_blank() {
            obj_api.get_bucket_info(ctx, &self.output_location.s3.bucket_name, BucketOptions::default()).await?;
            if self.output_location.s3.prefix.is_empty() {
                return Err(anyhow!("Prefix is a required parameter in OutputLocation"));
            }
            if self.output_location.s3.encryption.encryption_type != xhttp::AMZ_ENCRYPTION_AES {
                return Err(anyhow::Error::new(NotImplemented::default()));
            }
        }
        Ok(())
    }
}

// postRestoreOpts returns ObjectOptions with version-id from the POST restore object request for a given bucket and object.
pub async fn post_restore_opts(buckets: &BucketsState, ctx: &Ctx, request_head: &ReqHead, bucket: &str, object: &str) -> Result<ObjectOptions> {
    let versioned = buckets.bucket_versioning_sys.prefix_enabled(bucket, object).await;
    let version_suspended = buckets.bucket_versioning_sys.prefix_suspended(bucket, object).await;
    let vid = request_head.form().get_value(xhttp::VERSION_ID).trim().to_string();
    if !vid.is_empty() && vid != NULL_VERSION_ID {
        if let Err(err) = uuid::Uuid::parse_str(&vid) {
            s3_log_if(ctx, Err::<(), Error>(anyhow!("{err}")), &[]);
            return Err(anyhow::Error::new(InvalidVersionID {
                bucket: bucket.to_string(),
                object: object.to_string(),
                version_id: vid.clone(), ..Default::default()
            }));
        }
        if !versioned && !version_suspended {
            return Err(anyhow::Error::new(InvalidArgument {
                bucket: bucket.to_string(),
                object: object.to_string(),
                err: Some(anyhow!("version-id specified {vid} but versioning is not enabled on {bucket}").into()), ..Default::default()
            }));
        }
    }
    Ok(ObjectOptions {
        versioned: versioned,
        version_suspended: version_suspended,
        version_id: vid,
        ..Default::default()
    })
}



