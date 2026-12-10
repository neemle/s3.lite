//! The prefix of internal metadata keys at the `xl.meta` boundary.
//!
//! The process works with one logical prefix (`ReservedMetadataPrefixLower`). `xl.meta` stores the configured prefix
//! (`MetaPrefix`, `S3LITE_INTERNAL_META_PREFIX`). A version decoded from `xl.meta` is rewritten to the logical prefix
//! (both spellings are accepted, so objects written with either one read correctly), and a version about to be encoded
//! is rewritten to the configured one before its header (whose signature covers the keys) is computed.
#![warn(unused_must_use)]
use crate::cmd::xl_storage_format_v1::XlMetaV1Object;
use crate::cmd::xl_storage_format_v2::{XlMetaV2, XlMetaV2Version};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use indexmap::IndexMap;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;

/// Rewrites the keys of `m` that carry another internal prefix than `to`, keeping the order of the map. A map in which
/// nothing changes is not touched (a nil map stays nil).
fn rekey_index_map<V>(map: &mut msgp::Nilable<IndexMap<String, V>>, to: MetaPrefix) {
    if !map.keys().any(|k| to.changes(k)) {
        return;
    }
    let old = std::mem::take(&mut **map);
    for (k, value) in old {
        map.insert(to.to_stored(&k).into_owned(), value);
    }
}

/// Rewrites the internal keys of a metadata map to the prefix `to` (for metadata persisted outside xl.meta).
pub fn rekey_metadata(map: &mut HashMap<String, String>, to: MetaPrefix) {
    rekey_hash_map(map, to);
}

fn rekey_hash_map(map: &mut HashMap<String, String>, to: MetaPrefix) {
    if !map.keys().any(|k| to.changes(k)) {
        return;
    }
    let old = std::mem::take(map);
    for (k, value) in old {
        map.insert(to.to_stored(&k).into_owned(), value);
    }
}

impl XlMetaV2Version {
    /// Rewrites every internal metadata key and the prefix of every user metadata key of the version (object, delete marker and legacy object) to the prefix
    /// `to`: [`MetaPrefix::S3lite`] gives the logical form the process works with, the configured prefix gives the
    /// stored form.
    pub(crate) fn rekey(&mut self, to: MetaPrefix) {
        if let Some(object) = self.object_v2.as_mut() {
            rekey_index_map(&mut object.meta_sys, to);
            // the keys the user set follow the same spelling: the original server reads them as its own `x-<name>-meta-*`
            rekey_index_map(&mut object.meta_user, to);
        }
        if let Some(delete_marker) = self.delete_marker.as_mut() {
            rekey_index_map(&mut delete_marker.meta_sys, to);
        }
        if let Some(metadata) = self.object_v1.as_mut().and_then(|object| object.meta.as_mut()) {
            rekey_hash_map(metadata, to);
        }
    }

    /// The version as it is stored under the prefix `stored`.
    pub(crate) fn for_storage(mut self, stored: MetaPrefix) -> Self {
        self.rekey(stored);
        self
    }
}

/// What an `xl.meta` writer needs from the running server, handed to it when the drive builds the `xl.meta`
/// (`XlStorageHost::xl_meta_settings`): the prefix of internal metadata keys, the release stamp (`WrittenByVersion`) of
/// every version it adds and the limit of versions per object. The default is what the server has before it starts:
/// the s3.lite prefix, stamp `0`, unlimited versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XlMetaSettings {
    pub meta_prefix: MetaPrefix,
    pub version_unix: u64,
    pub max_versions: i64,
}

impl Default for XlMetaSettings {
    fn default() -> Self {
        Self { meta_prefix: MetaPrefix::default(), version_unix: 0, max_versions: i64::MAX }
    }
}

impl XlMetaV2 {
    /// An empty `xl.meta` that stores internal metadata keys under `stored` (stamp `0`, unlimited versions).
    pub fn with_prefix(stored: MetaPrefix) -> Self {
        Self::with_settings(XlMetaSettings { meta_prefix: stored, ..Default::default() })
    }

    /// An empty `xl.meta` that writes with the given settings.
    pub fn with_settings(settings: XlMetaSettings) -> Self {
        Self { settings, ..Default::default() }
    }

}

impl XlMetaV1Object {
    /// The metadata of a legacy `xl.json` object in the logical prefix.
    pub(crate) fn logical_meta(&self) -> HashMap<String, String> {
        let mut metadata = self.meta.clone().unwrap_or_default();
        rekey_hash_map(&mut metadata, MetaPrefix::S3lite);
        metadata
    }
}
