use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::{HostPorts, RequestError};
use crate::internal::{crypto, kms};
use crate::batch_rotate::batch_key_rotation_type::BatchKeyRotationType;
use crate::batch_rotate::constants::{SSEKMS, SSES3};
use crate::batch_rotate::batch_rotate::batch_key_rotate_context;

// BatchJobKeyRotateEncryption defines key rotation encryption options passed
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobKeyRotateEncryption {
    #[serde(rename = "type", default)]
    pub type_: BatchKeyRotationType,
    #[serde(rename = "key", default)]
    pub key: String,
    #[serde(rename = "context", default)]
    pub context: String,
}

impl BatchJobKeyRotateEncryption {
// Validate validates input key rotation encryption options.
    pub async fn ensure_valid(&self, config: HostPorts<'_>) -> Result<()> {
        self.validate(config).await?;
        Ok(())
    }

// validate also returns a fresh context for the actual rotation. Validation's
    // probe entry is added to a separate map, never to the object's context.
    pub async fn validate(&self, config: HostPorts<'_>) -> Result<kms::Context> {
        if self.type_ != SSES3 && self.type_ != SSEKMS {
            return Err(RequestError::InvalidArgument.into());
        }
        let spaces = self.key.starts_with(' ') || self.key.ends_with(' ');
        if self.type_ == SSEKMS && spaces {
            return Err(anyhow::Error::new(crypto::SseError::InvalidEncryptionKeyID));
        }
        if self.type_ != SSEKMS {
            return Ok(kms::Context::default());
        }
        let context = batch_key_rotate_context(&self.context)?;
        if let Some(kms_client) = config.kms.kms() {
            let mut probe = context.0.clone();
            probe.insert("s3.lite batch API".to_string(), "batchrotate".to_string()); // Context for a test key operation
            kms_client.generate_key(&mut kms::GenerateKeyRequest { name: self.key.clone(), associated_data: kms::Context(probe), ..Default::default() }).await?;
        }
        Ok(context)
    }
}
