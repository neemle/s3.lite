
/// A host that hands the same drive out for every endpoint.
pub(super) struct OneDrive(pub(super) std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI>);

impl s3lite_erasure::env::EngineHost for OneDrive {
    fn new_storage_api(
        &self,
        _endpoint: s3lite_types::cmd::Endpoint,
        _options: s3lite_erasure::env::StorageOpts,
    ) -> anyhow::Result<std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI>> {
        Ok(self.0.clone())
    }
}
