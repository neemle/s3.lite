use crate::types::AdvancedRemoveOptions;

/// RemoveObjectOptions represents options specified by user for RemoveObject call
#[derive(Debug, Clone, Default)]
pub struct RemoveObjectOptions {
    pub force_delete: bool,
    pub version_id: String,
    pub internal: AdvancedRemoveOptions,
}
