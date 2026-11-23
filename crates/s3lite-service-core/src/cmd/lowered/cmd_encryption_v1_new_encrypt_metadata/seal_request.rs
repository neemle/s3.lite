use crate::cmd::{
    EncryptionError, HostPorts,
};
use s3lite_crypto::internal::crypto::Type;
use std::collections::HashMap;
use anyhow::Result;
use s3lite_kernel::domain::kernel::pathx;
use s3lite_crypto::internal::{crypto, kms};

/// What `newEncryptMetadataWith` seals a new object key for (one value instead of six arguments).
pub struct SealRequest<'a> {
    pub kind: Option<&'static dyn crypto::Type>,
    pub key_id: &'a str,
    pub key: &'a [u8],
    pub bucket: &'a str,
    pub object: &'a str,
    pub crypto_ctx: kms::Context,
}

impl SealRequest<'_> {
    /// SSE-S3: the key comes from the default KMS key.
    pub async fn seal_with_default_kms_key(&self, config: HostPorts<'_>, metadata: &mut HashMap<String, String>) -> Result<crypto::ObjectKey> {
        let kms = config.kms.kms().ok_or_else(|| anyhow::Error::new(EncryptionError::KMSNotConfigured))?;
        let generated = kms
            .generate_key(&mut kms::GenerateKeyRequest { associated_data: kms::Context::from([(self.bucket.to_string(), pathx::join(&[self.bucket, self.object]))]), ..Default::default() })
            .await?;

        let object_key = crypto::generate_key(&generated.plaintext, None);
        let sealed_key = object_key.seal(&generated.plaintext, crypto::generate_iv(None), &crypto::S3.string(), crypto::ObjectPath { bucket: self.bucket, object: self.object });
        *metadata = crypto::S3.create_metadata(Some(std::mem::take(metadata)), &generated.key_id, &generated.ciphertext, &sealed_key);
        Ok(object_key)
    }

    /// SSE-KMS: the key is the one the client names.
    pub async fn seal_with_named_kms_key(&self, config: HostPorts<'_>, metadata: &mut HashMap<String, String>) -> Result<crypto::ObjectKey> {
        let kms = config.kms.kms().ok_or_else(|| anyhow::Error::new(EncryptionError::KMSNotConfigured))?;

        // If the context does not contain the bucket key
        // we must add it for key generation. However,
        // the context must be stored exactly like the
        // client provided it. Therefore, we create a copy
        // of the client provided context and add the bucket
        // key, if not present.
        let mut kms_ctx = kms::Context::default();
        kms_ctx.extend(self.crypto_ctx.iter().map(|(name, value)| (name.clone(), value.clone())));
        if !kms_ctx.contains_key(self.bucket) {
            kms_ctx.insert(self.bucket.to_string(), pathx::join(&[self.bucket, self.object]));
        }
        let generated = match kms.generate_key(&mut kms::GenerateKeyRequest { name: self.key_id.to_string(), associated_data: kms_ctx, ..Default::default() }).await {
            Ok(generated) => generated,
            Err(err) if s3lite_errkit::has(&err, &kms::ERR_KEY_NOT_FOUND) => return Err(anyhow::Error::new(EncryptionError::KMSKeyNotFound)),
            Err(err) => return Err(err),
        };

        let object_key = crypto::generate_key(&generated.plaintext, None);
        let sealed_key = object_key.seal(&generated.plaintext, crypto::generate_iv(None), &crypto::S3KMS.string(), crypto::ObjectPath { bucket: self.bucket, object: self.object });
        *metadata = crypto::S3KMS.create_metadata(Some(std::mem::take(metadata)), crypto::KmsDataKey { key_id: &generated.key_id, ciphertext: &generated.ciphertext }, &sealed_key, &self.crypto_ctx);
        Ok(object_key)
    }

    /// SSE-C: the key is the one the client provides.
    pub fn seal_with_customer_key(&self, metadata: &mut HashMap<String, String>) -> crypto::ObjectKey {
        let object_key = crypto::generate_key(self.key, None);
        let sealed_key = object_key.seal(self.key, crypto::generate_iv(None), &crypto::SSEC.string(), crypto::ObjectPath { bucket: self.bucket, object: self.object });
        *metadata = crypto::SSEC.create_metadata(Some(std::mem::take(metadata)), &sealed_key);
        object_key
    }
}
