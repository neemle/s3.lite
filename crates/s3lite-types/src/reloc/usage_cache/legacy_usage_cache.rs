use crate::prelude::Result;
use crate::reloc::usage_cache::DataUsageCache;

// LegacyUsageCache - a cache file layout of an older version (decode only), migrated to the current dataUsageCache.
pub(super) trait LegacyUsageCache: Default {
    fn decode(&mut self, raw: &[u8]) -> Result<()>;
    // upgrade replaces `d.Info` and `d.Cache` with the migrated content.
    fn upgrade(&self, destination: &mut DataUsageCache);
}
