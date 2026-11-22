//! Items lowered out of `cmd/restore_attempt/part_01_restore_attempt_key` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::OBJECT_TYPE;
use std::sync::Arc;
use std::time::Duration;
use s3lite_types::domain::types::ErasureError;
use anyhow::Error;
use s3lite_types::cmd::FileInfo;
use std::collections::HashMap;
use s3lite_types::cmd::RESTORE_ATTEMPT_KEY;
use s3lite_types::cmd::RestoreAttempt;
use crate::cmd::RevisionKey;
use s3lite_types::cmd::XL_META_VERSION;
use s3lite_types::cmd::XlMetaV2ShallowVersion;
use s3lite_types::cmd::XlMetaV2Version;
use crate::cmd::version_revision;
use std::sync::LazyLock;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;

pub trait RestoreAttemptGeneration {
    fn owns_generation(&self, r#gen: &RestoreGeneration, bucket: &str, object: &str) -> bool;
}

impl RestoreAttemptGeneration for RestoreAttempt {
    // ownsGeneration reports whether the attempt owns the authoritative
    // generation of the version. Where the drives disagree only in their restore
    // fields, see restoreGeneration, it owns the version only when its marker is
    // the only ongoing marker there: holding one of several is not enough.
    fn owns_generation(&self, r#gen: &RestoreGeneration, bucket: &str, object: &str) -> bool {
        let object_info = r#gen.fi.to_object_info(&s3lite_types::cmd::NoDecrypter, bucket, object, false);
        if !r#gen.split {
            return self.owns(&object_info);
        }
        self.targets(&object_info) && r#gen.ongoing.len() == 1 && r#gen.ongoing.get(&self.id).copied().unwrap_or(false)
    }
}

// restoreGeneration is the metadata generation of one version that the drives
// of a set hold authoritatively: the revision (header and normalized metadata
// digest, versionRevision) that at least max(n/2+1, its read quorum) drives
// hold. drives has each drive's own copy of it, with that drive's erasure
// index and inline data, and an invalid entry where a drive holds another or
// no revision; disks has nil there.
//
// A failed restore status write can leave drives that differ only in their
// restore fields, with no revision on a quorum. Then the generation is the
// restore-neutral revision that a quorum holds once those fields are left
// out: fi has no restore fields, and ongoing names the attempts whose
// ongoing marker some of its drives hold ("" for one without an attempt).
// Every other field, protection included, still needs the quorum.
//
// revs has, for every drive that holds the version, the full revision of the
// entry it holds, whether or not that revision is the generation; nil where a
// drive does not hold the version or cannot be read. A native restore's
// commit compares the drives against it later, see restorePublication.
#[derive(Clone, Default)]
pub struct RestoreGeneration {
    pub fi: FileInfo,
    pub drives: Vec<FileInfo>,
    pub disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub split: bool,
    pub ongoing: HashMap<String, bool>,
    pub revs: Vec<Option<RevisionKey>>,
}

// restoreFieldKeys are the metadata keys a restore status write sets.
pub(crate) static RESTORE_FIELD_KEYS: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![xhttp::AMZ_RESTORE, xhttp::AMZ_RESTORE_EXPIRY_DAYS, xhttp::AMZ_RESTORE_REQUEST_DATE, RESTORE_ATTEMPT_KEY]);

/// The restore fields that the metadata of one drive holds, next to a key that tells equal sets of fields apart.
pub(crate) fn restore_fields_of(meta: &FileInfo) -> (String, HashMap<String, String>) {
    let mut key = String::new();
    let mut fields: HashMap<String, String> = HashMap::new();
    for field_key in RESTORE_FIELD_KEYS.iter() {
        if let Some(value) = meta.metadata.get(*field_key) {
            fields.insert(field_key.to_string(), value.clone());
            key.push_str(&format!("{}:{}={}:{};", field_key.len(), field_key, value.len(), value));
        }
    }
    (key, fields)
}

// restoreHealMeta returns latest, the metadata heal copies to drives that
// lack the version, with the restore fields that at least quorum drives of
// that version hold. When some drive holds restore fields and no set of
// them has the quorum, healing the version waits.
pub(crate) fn restore_heal_meta(metas: &[FileInfo], latest: FileInfo, quorum: usize) -> (FileInfo, Option<Error>) {
    let mut latest = latest;
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut fields: HashMap<String, HashMap<String, String>> = HashMap::new();
    for meta in metas.iter().filter(|meta| meta.is_valid() && !meta.deleted && meta.mod_time == latest.mod_time) {
        let (key, meta_fields) = restore_fields_of(meta);
        *counts.entry(key.clone()).or_insert(0) += 1;
        fields.insert(key, meta_fields);
    }
    let some_drive_holds_restore_fields = fields.values().any(|fields| !fields.is_empty());
    let Some((best, best_count)) = counts.iter().max_by_key(|(_, count)| **count).filter(|_| some_drive_holds_restore_fields) else {
        return (latest, None);
    };
    if *best_count < quorum {
        return (latest, Some(ErasureError::ReadQuorum.into()));
    }
    for field_key in RESTORE_FIELD_KEYS.iter() {
        latest.metadata.remove(*field_key);
    }
    latest.metadata.extend(fields[best].clone());
    (latest, None)
}

// restoreNeutralRevision is the revision of ver without its restore fields; none for an entry that is no object version.
pub(crate) fn restore_neutral_revision(ver: &XlMetaV2ShallowVersion, meta_v: u8) -> Option<RevisionKey> {
    let mut version = XlMetaV2Version::default();
    version.unmarshal_v(meta_v, &ver.meta).ok()?;
    // Only an object version has a body.
    let mut object = version.object_v2.as_deref().cloned().filter(|_| version.type_ == OBJECT_TYPE)?;
    for field_key in RESTORE_FIELD_KEYS.iter() {
        object.meta_user.swap_remove(*field_key);
        object.meta_sys.shift_remove(*field_key);
    }
    version.object_v2 = Some(Box::new(object));
    // Encoding a version that decoded cannot fail.
    let metadata = version.marshal_msg(Vec::new()).ok()?;
    Some(version_revision(&XlMetaV2ShallowVersion { header: version.header(), meta: metadata }, XL_META_VERSION))
}

/// Waits for `delay`; false when `shutdown` ends (the server stops) meanwhile.
pub(crate) async fn sleep_unless_cancelled(shutdown: &Ctx, delay: Duration) -> bool {
    tokio::select! {
        _ = shutdown.cancelled() => false,
        _ = tokio::time::sleep(delay) => true,
    }
}

// local type revision struct { ver, metaV, count } of readRestoreGeneration
#[derive(Clone)]
pub(crate) struct Revision {
    pub ver: XlMetaV2ShallowVersion,
    pub meta_v: u8,
    pub count: usize,
}
