use s3lite_types::reloc::usage_cache::DataUsageHash;

#[derive(Debug, Clone, Default)]
pub struct CachedFolder {
    pub name: String,
    pub parent: Option<DataUsageHash>,
    pub object_heal_prob_div: u32,
}
