use crate::cmd::admin_bucket_handlers::ImportedConfig;

// type importMetadataFields map[string]struct{}
/// The config files of one bucket that the import has set.
#[derive(Default, Clone)]
pub(crate) struct ImportMetadataFields(pub(super) std::collections::HashSet<ImportedConfig>);

impl ImportMetadataFields {
pub fn add(&mut self, config: ImportedConfig) {
        self.0.insert(config);
    }

pub fn has(&self, config: ImportedConfig) -> bool {
        self.0.contains(&config)
    }

pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
