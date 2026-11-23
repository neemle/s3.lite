use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::admin_types;

// HealRun heals the objects under a prefix in the sets of the pools.
pub(super) struct HealRun<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) scope: BucketPrefix<'a>,
    pub(super) options: &'a admin_types::HealOpts,
    pub(super) heal_entry: HealEntryFn,
}

impl HealRun<'_> {
// Heals the sets of one pool, at most three at a time; returns the error of each set.
    pub(super) async fn heal_sets(&self, erasure_set: &ErasureSets) -> Vec<Option<Error>> {
        let mut errs: Vec<Option<Error>> = (0..erasure_set.sets.len()).map(|_| None).collect();
        // wk := workers.New(3); wk.Take(); go func() {...}; wk.Wait()
        // -- expressed as a bounded concurrent stream of at most 3 sets
        let mut wanted: Vec<(usize, Arc<ErasureObjects>)> = Vec::new();
        for (set_index, set) in erasure_set.sets.iter().enumerate() {
            if self.options.set.is_none_or(|only| only == set_index as i64) {
                wanted.push((set_index, set.clone()));
            }
        }
        use futures::StreamExt;
        let healing = futures::stream::iter(wanted).map(|(set_index, set)| {
            let heal_entry = self.heal_entry.clone();
            async move {
                (set_index, set.list_and_heal(self.ctx, HealListing { bucket: self.scope.bucket, prefix: self.scope.prefix, recursive: self.options.recursive, scan_mode: self.options.scan_mode }, heal_entry).await)
            }
        });
        let results: Vec<(usize, Result<()>)> = healing.buffer_unordered(3).collect().await;
        for (set_index, result) in results {
            errs[set_index] = result.err();
        }
        errs
    }
}
