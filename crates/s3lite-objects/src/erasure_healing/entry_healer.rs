use crate::*;
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::erasure_healing::heal_entry_fn::HealEntryFn;

/// Heals the entries a lister reports; a failed heal cancels the listing.
pub(super) struct EntryHealer {
    pub(super) heal_entry: HealEntryFn,
    pub(super) cancel: Ctx,
    pub(super) bucket: String,
    pub(super) prefix: String,
    pub(super) recursive: bool,
    pub(super) scan_mode: admin_types::HealScanMode,
}

impl EntryHealer {
pub(super) fn heal(&self, entry: MetaCacheEntry) -> futures::future::BoxFuture<'static, ()> {
        if !self.recursive && self.prefix != entry.name {
            return Box::pin(async {});
        }
        let healed = (self.heal_entry)(self.bucket.clone(), entry, self.scan_mode);
        let cancel = self.cancel.clone();
        Box::pin(async move {
            if healed.await.is_err() {
                cancel.cancel();
            }
        })
    }

/// Heals the entry the drives agree on the most; when they do not agree, the first one found is healed nonetheless.
    pub(super) fn heal_partial(&self, entries: &mut MetaCacheEntries) -> futures::future::BoxFuture<'static, ()> {
        // How to resolve partial results.
        let mut resolver = MetadataResolutionParams {
            dir_quorum: 1,
            obj_quorum: 1,
            bucket: self.bucket.clone(),
            strict: false, // Allow less strict matching.
            ..Default::default()
        };
        let (resolved, is_resolved) = entries.resolve(&mut resolver);
        let entry = if is_resolved { resolved } else { entries.first_found().0.cloned() };
        match entry {
            Some(entry) => self.heal(entry),
            None => Box::pin(async {}),
        }
    }
}
