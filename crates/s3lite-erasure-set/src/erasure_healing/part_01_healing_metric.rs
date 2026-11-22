use std::sync::Arc;
use s3lite_service_core::cmd::AuditLogOptions;
use s3lite_erasure_sets::AuditObjectOp;
use s3lite_types::cmd::CHECK_PART_FILE_CORRUPT;
use s3lite_types::cmd::CHECK_PART_FILE_NOT_FOUND;
use s3lite_service_core::cmd::ErasureObjects;
use anyhow::Error;
use s3lite_types::cmd::FileInfo;
use std::collections::HashMap;
use s3lite_service_core::cmd::HealEntryFn;
use s3lite_service_core::cmd::HealListing;
use s3lite_scanner::HealingMetric;
use crate::HealMetaError::LegacyXLMeta;
use s3lite_metacache::cmd::ListPathRawOptions;
use s3lite_metacache::cmd::MetaCacheEntries;
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_metacache::cmd::MetadataResolutionParams;
use crate::HealMetaError::OutdatedXLMeta;
use crate::HealMetaError::PartCorrupt;
use crate::HealMetaError::PartMissing;
use anyhow::Result;
use s3lite_types::cmd::StorageError;
use anyhow::anyhow;
use s3lite_service_core::cmd::audit_log_internal;
use s3lite_metacache::cmd::base_dir_from_prefix;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_service_core::cmd::is_err;
use s3lite_metacache::cmd::list_path_raw;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use crate::internal::logger;

//go:generate stringer -type=healingMetric -trimprefix=healingMetric $GOFILE


pub const HEALING_METRIC_OBJECT: HealingMetric = 1;
pub const HEALING_METRIC_CHECK_ABANDONED_PARTS: HealingMetric = 2;

// err == sentinel (Go error identity comparison)
pub fn error_equals(err: &Option<Error>, sentinel: &dyn s3lite_errkit::ErrMatch) -> bool {
    match err {
        Some(error) => sentinel.matches(error),
        None => false,
    }
}



/// Heals the entries a lister reports; a failed heal cancels the listing.
struct EntryHealer {
    heal_entry: HealEntryFn,
    cancel: Ctx,
    bucket: String,
    prefix: String,
    recursive: bool,
    scan_mode: admin_types::HealScanMode,
}

impl EntryHealer {
    fn heal(&self, entry: MetaCacheEntry) -> futures::future::BoxFuture<'static, ()> {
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
    fn heal_partial(&self, entries: &mut MetaCacheEntries) -> futures::future::BoxFuture<'static, ()> {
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

impl ErasureObjects {
    // List a prefix or a single object versions and heal
    pub async fn list_and_heal(&self, ctx: &Ctx, listing: HealListing<'_>, heal_entry: HealEntryFn) -> Result<()> {
        let ctx = ctx.child();
        let cancel = ctx.clone();

        let (disks, _) = self.get_online_disks_with_healing(false).await;
        if disks.is_empty() {
            cancel.cancel();
            return Err(anyhow!("listAndHeal: No non-healing drives found"));
        }

        let path = base_dir_from_prefix(listing.prefix);
        let filter_prefix = if path == listing.prefix { String::new() } else { listing.prefix.strip_prefix(&path).unwrap_or(listing.prefix).trim_matches('/').to_string() };

        let healer = Arc::new(EntryHealer { heal_entry, cancel: cancel.clone(), bucket: listing.bucket.to_string(), prefix: listing.prefix.to_string(), recursive: listing.recursive, scan_mode: listing.scan_mode });
        let (agreed_healer, partial_healer) = (healer.clone(), healer);
        let options = ListPathRawOptions {
            disks,
            bucket: listing.bucket.to_string(),
            path,
            filter_prefix,
            recursive: listing.recursive,
            forward_to: String::new(),
            min_disks: 1,
            report_not_found: false,
            agreed: Some(Box::new(move |entry: MetaCacheEntry| agreed_healer.heal(entry))),
            partial: Some(Box::new(move |entries: &mut MetaCacheEntries, _: &[Option<Error>]| partial_healer.heal_partial(entries))),
            finished: None,
            ..Default::default()
        };

        let listed = list_path_raw(&ctx, options).await;
        cancel.cancel();
        // TODO(port): Go formats the options with %#v
        listed.map_err(|err| anyhow!("listPathRaw returned {}: opts({})", err, "listPathRawOptions"))
    }
}



// Only heal on disks where we are sure that healing is needed. We can expand
// this list as and when we figure out more errors can be added to this list safely.
// The reason is `erErr` itself when it is set (the caller already holds it); only the metadata reasons are new.
pub fn should_heal_object_on_disk(er_err: Option<&Error>, parts_errs: &[i32], metadata: &FileInfo, latest_meta: &FileInfo) -> (bool, bool, Option<Error>) {
    if let Some(error) = er_err {
        let is_lost = [StorageError::FileNotFound, StorageError::FileVersionNotFound, StorageError::FileCorrupt].iter().any(|lost| s3lite_errkit::has(error, lost));
        return (is_lost, is_lost, None);
    }
    if metadata.xlv1 {
        // Legacy means heal always
        // always check first.
        return (true, true, Some(anyhow::Error::new(HealMetaError::LegacyXLMeta)));
    }
    if !latest_meta.equals(metadata) {
        return (true, true, Some(anyhow::Error::new(HealMetaError::OutdatedXLMeta)));
    }
    if !metadata.deleted && !metadata.is_remote() {
        // If xl.meta was read fine but there may be problem with the part.N files.
        if let Some(reason) = parts_errs.iter().find_map(|part_err| HealMetaError::of_part(*part_err)) {
            return (true, false, Some(anyhow::Error::new(reason)));
        }
    }
    (false, false, None)
}

pub use s3lite_types::reloc::erasure::{X_SRV_DATA_MOV, X_SRV_HEALING};

impl ErasureObjects {
    pub fn audit_heal_object(&self, ctx: &Ctx, result: &admin_types::HealResultItem, err: Option<&Error>) {
        if logger::audit_targets().is_empty() {
            return;
        }

        let mut options = AuditLogOptions {
            event: "HealObject".to_string(),
            bucket: result.bucket.clone(),
            object: decode_dir_object(&result.object),
            version_id: result.version_id.clone(),
            ..Default::default()
        };
        if let Some(err) = err {
            options.error = err.to_string();
        }

        let (before, after) = result.get_corrupted_counts();
        if before > 0 && before == after {
            options.error = format!("unable to heal {before} corrupted blocks on drives");
        }

        let (before, after) = result.get_missing_counts();
        if before > 0 && before == after {
            options.error = format!("unable to heal {before} missing blocks on drives");
        }

        options.tags = HashMap::new();
        options.tags.insert("healObject".to_string(), AuditObjectOp {
            name: options.object.clone(),
            pool: (self.pool_index + 1) as i32,
            set: (self.set_index + 1) as i32,
        }.string());

        audit_log_internal(&self.deps.rt, ctx, options);
    }
}

pub fn object_err_to_drive_state(reason: Option<&Error>) -> String {
    match reason {
        None => admin_types::DRIVE_STATE_OK.to_string(),
        Some(reason) => {
            if is_err(reason, &[&StorageError::DiskNotFound]) {
                admin_types::DRIVE_STATE_OFFLINE.to_string()
            } else if is_err(reason, &[&StorageError::FileNotFound, &StorageError::FileVersionNotFound, &StorageError::VolumeNotFound, &HealMetaError::PartMissing, &HealMetaError::OutdatedXLMeta, &HealMetaError::LegacyXLMeta]) {
                admin_types::DRIVE_STATE_MISSING.to_string()
            } else if is_err(reason, &[&StorageError::FileCorrupt, &HealMetaError::PartCorrupt]) {
                admin_types::DRIVE_STATE_CORRUPT.to_string()
            } else {
                format!("{} ({})", admin_types::DRIVE_STATE_UNKNOWN, reason.to_string())
            }
        }
    }
}

// Why a version needs healing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum HealMetaError {
    #[error("legacy XL meta")]
    LegacyXLMeta,
    #[error("outdated XL meta")]
    OutdatedXLMeta,
    #[error("part corrupt")]
    PartCorrupt,
    #[error("part missing")]
    PartMissing,
}

impl HealMetaError {
    /// The reason a part check result asks for healing, if it does.
    fn of_part(part_err: i32) -> Option<Self> {
        match part_err {
            CHECK_PART_FILE_NOT_FOUND => Some(Self::PartMissing),
            CHECK_PART_FILE_CORRUPT => Some(Self::PartCorrupt),
            _ => None,
        }
    }
}
