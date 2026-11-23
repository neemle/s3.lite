use crate::admin_types;
use crate::internal::kms;

/// A KMS that does not answer.
pub(super) struct DownKms;

#[async_trait::async_trait]
impl kms::Conn for DownKms {
    async fn version(&self) -> anyhow::Result<String> {
        Err(anyhow::anyhow!("down"))
    }

    async fn ap_is(&self) -> anyhow::Result<Vec<admin_types::KMSAPI>> {
        Err(anyhow::anyhow!("down"))
    }

    async fn status(&self) -> anyhow::Result<std::collections::HashMap<String, admin_types::ItemState>> {
        Err(anyhow::anyhow!("down"))
    }

    async fn create_key(&self, _request: &kms::CreateKeyRequest) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("down"))
    }

    async fn list_keys(&self, _request: &kms::ListRequest) -> anyhow::Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        Err(anyhow::anyhow!("down"))
    }

    async fn generate_key(&self, _request: &kms::GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        Err(anyhow::anyhow!("down"))
    }

    async fn decrypt(&self, _request: &kms::DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("down"))
    }

    async fn mac(&self, _request: &kms::MACRequest) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("down"))
    }
}
