use crate::types::AdvancedObjectTaggingOptions;

#[derive(Debug, Clone, Default)]
pub struct RemoveObjectTaggingOptions {
    pub version_id: String,
    pub internal: AdvancedObjectTaggingOptions,
}
