//! The prefix of internal metadata keys at the `xl.meta` boundary.
//!
//! The process works with one logical prefix (`ReservedMetadataPrefixLower`). `xl.meta` stores the configured prefix
//! (`MetaPrefix`, `S3LITE_INTERNAL_META_PREFIX`). A version decoded from `xl.meta` is rewritten to the logical prefix
//! (both spellings are accepted, so objects written with either one read correctly), and a version about to be encoded
//! is rewritten to the configured one before its header (whose signature covers the keys) is computed.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use indexmap::IndexMap;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;

/// Rewrites the keys of `m` that carry another internal prefix than `to`, keeping the order of the map. A map in which
/// nothing changes is not touched (a nil map stays nil).
fn rekey_index_map<V>(m: &mut msgp::Nilable<IndexMap<String, V>>, to: MetaPrefix) {
    if !m.keys().any(|k| to.changes(k)) {
        return;
    }
    let old = std::mem::take(&mut **m);
    for (k, v) in old {
        m.insert(to.to_stored(&k).into_owned(), v);
    }
}

/// Rewrites the internal keys of a metadata map to the prefix `to` (for metadata persisted outside xl.meta).
pub fn rekey_metadata(m: &mut HashMap<String, String>, to: MetaPrefix) {
    rekey_hash_map(m, to);
}

fn rekey_hash_map(m: &mut HashMap<String, String>, to: MetaPrefix) {
    if !m.keys().any(|k| to.changes(k)) {
        return;
    }
    let old = std::mem::take(m);
    for (k, v) in old {
        m.insert(to.to_stored(&k).into_owned(), v);
    }
}

impl xlMetaV2Version {
    /// Rewrites every internal metadata key of the version (object, delete marker and legacy object) to the prefix
    /// `to`: [`MetaPrefix::S3lite`] gives the logical form the process works with, the configured prefix gives the
    /// stored form.
    pub fn rekey(&mut self, to: MetaPrefix) {
        if let Some(o) = self.ObjectV2.as_mut() {
            rekey_index_map(&mut o.MetaSys, to);
        }
        if let Some(d) = self.DeleteMarker.as_mut() {
            rekey_index_map(&mut d.MetaSys, to);
        }
        if let Some(meta) = self.ObjectV1.as_mut().and_then(|o| o.Meta.as_mut()) {
            rekey_hash_map(meta, to);
        }
    }

    /// The version as it is stored under the prefix `stored`.
    pub fn for_storage(mut self, stored: MetaPrefix) -> Self {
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

impl xlMetaV2 {
    /// An empty `xl.meta` that stores internal metadata keys under `stored` (stamp `0`, unlimited versions).
    pub fn with_prefix(stored: MetaPrefix) -> Self {
        Self::with_settings(XlMetaSettings { meta_prefix: stored, ..Default::default() })
    }

    /// An empty `xl.meta` that writes with the given settings.
    pub fn with_settings(settings: XlMetaSettings) -> Self {
        Self { settings, ..Default::default() }
    }

    /// The prefix this `xl.meta` writes.
    pub fn stored_prefix(&self) -> MetaPrefix {
        self.settings.meta_prefix
    }
}

impl xlMetaV1Object {
    /// The metadata of a legacy `xl.json` object in the logical prefix.
    pub fn logical_meta(&self) -> HashMap<String, String> {
        let mut m = self.Meta.clone().unwrap_or_default();
        rekey_hash_map(&mut m, MetaPrefix::S3lite);
        m
    }
}

impl FileInfo {
    /// Rewrites the internal metadata keys to the prefix `to`: [`MetaPrefix::S3lite`] gives the logical form the process
    /// works with (any spelling is accepted), the configured prefix gives the form sent to another node.
    pub fn rekey(&mut self, to: MetaPrefix) {
        rekey_hash_map(&mut self.Metadata, to);
    }

    /// The `FileInfo` as it travels between nodes under the prefix `wire`.
    pub fn for_wire(mut self, wire: MetaPrefix) -> Self {
        self.rekey(wire);
        self
    }

    /// The `FileInfo` received from another node, in the logical prefix.
    pub fn from_wire(self) -> Self {
        self.for_wire(MetaPrefix::S3lite)
    }
}

impl FileInfoVersions {
    /// Like [`FileInfo::for_wire`] for every version.
    pub fn for_wire(mut self, wire: MetaPrefix) -> Self {
        self.Versions.iter_mut().for_each(|fi| fi.rekey(wire));
        self
    }

    /// Like [`FileInfo::from_wire`] for every version.
    pub fn from_wire(self) -> Self {
        self.for_wire(MetaPrefix::S3lite)
    }
}
