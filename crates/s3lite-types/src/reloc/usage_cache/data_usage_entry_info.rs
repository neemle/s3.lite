use crate::reloc::usage_cache::DataUsageEntry;

//msgp:ignore dataUsageEntryInfo
#[derive(Debug, Clone, Default)]
pub struct DataUsageEntryInfo {
    pub name: String,
    pub parent: String,
    pub entry: DataUsageEntry,
}
