use crate::types::AdvancedObjectTaggingOptions;

#[derive(Debug, Clone, Default)]
pub struct PutObjectTaggingOptions {
    pub version_id: String,
    pub internal: AdvancedObjectTaggingOptions,
}
