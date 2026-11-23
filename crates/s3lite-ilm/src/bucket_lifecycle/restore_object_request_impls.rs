use crate::cmd::{ObjectLayer, RestoreObjectRequestValidate};
use crate::internal::http as xhttp;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use anyhow::{Result, anyhow};
use s3lite_types::reloc::ilm::{RestoreObjectRequest, SELECT_RESTORE_REQUEST, SelectParameters};
use s3lite_types::cmd::{BucketOptions, NotImplemented};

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
