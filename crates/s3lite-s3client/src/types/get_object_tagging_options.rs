use crate::types::AdvancedObjectTaggingOptions;

#[derive(Debug, Clone, Default)]
pub struct GetObjectTaggingOptions {
    pub version_id: String,
    pub internal: AdvancedObjectTaggingOptions,
}
