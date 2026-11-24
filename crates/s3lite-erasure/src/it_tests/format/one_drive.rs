
/// A host that hands the same drive out for every endpoint.
pub(super) struct OneDrive(pub(super) std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI>);

impl crate::env::EngineHost for OneDrive {
    fn new_storage_api(
        &self,
        _endpoint: s3lite_types::cmd::Endpoint,
        _options: crate::env::StorageOpts,
    ) -> anyhow::Result<std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI>> {
        Ok(self.0.clone())
    }
}
