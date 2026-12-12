//! The prefix of internal metadata keys at the `xl.meta` boundary.
//!
//! The process works with one logical prefix (`ReservedMetadataPrefixLower`). `xl.meta` stores the configured prefix
//! (`MetaPrefix`, `S3LITE_INTERNAL_META_PREFIX`). A version decoded from `xl.meta` is rewritten to the logical prefix
//! (both spellings are accepted, so objects written with either one read correctly), and a version about to be encoded
//! is rewritten to the configured one before its header (whose signature covers the keys) is computed.
#![warn(unused_must_use)]
use crate::cmd::xl_storage_format_v1::XlMetaV1Object;
use crate::cmd::xl_storage_format_v2::sys_meta::{decode_versions, decode_xl_headers, is_indexed_meta_v2};
use crate::cmd::xl_storage_format_v2::{XlMetaV2, XlMetaV2ShallowVersion, XlMetaV2Version};
use crate::reloc::usage_cache::msgp;
use std::collections::{HashMap, HashSet};
use indexmap::IndexMap;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;

/// The entries with their keys rewritten to the prefix `to`, in the order they came. Two keys that ask for the same name (the
/// `x-<name>-meta-a` an older server wrote and an `x-s3lite-meta-a` beside it, or the same key in two letter cases of the prefix)
/// must not swallow each other's value: a key that already has the name keeps it, among the others the smallest key takes it,
/// and the rest keep the key they have. No value is lost, and what is kept does not depend on the order of a hash map.
fn rekeyed<V>(entries: Vec<(String, V)>, to: MetaPrefix) -> Vec<(String, V)> {
    let mut taken: HashSet<String> = entries.iter().filter(|(key, _)| !to.changes(key)).map(|(key, _)| key.clone()).collect();
    let mut asking: Vec<usize> = (0..entries.len()).filter(|&index| to.changes(&entries[index].0)).collect();
    asking.sort_by(|&left, &right| entries[left].0.cmp(&entries[right].0));
    let mut names: Vec<Option<String>> = vec![None; entries.len()];
    for index in asking {
        let wanted = to.to_stored(&entries[index].0).into_owned();
        if taken.insert(wanted.clone()) {
            names[index] = Some(wanted);
        }
    }
    entries.into_iter().zip(names).map(|((key, value), name)| (name.unwrap_or(key), value)).collect()
}

/// Rewrites the keys of `m` that carry another internal prefix than `to`, keeping the order of the map. A map in which
/// nothing changes is not touched (a nil map stays nil).
fn rekey_index_map<V>(map: &mut msgp::Nilable<IndexMap<String, V>>, to: MetaPrefix) {
    if !map.keys().any(|k| to.changes(k)) {
        return;
    }
    let old: Vec<(String, V)> = std::mem::take(&mut **map).into_iter().collect();
    for (key, value) in rekeyed(old, to) {
        map.insert(key, value);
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
    let old: Vec<(String, String)> = std::mem::take(map).into_iter().collect();
    map.extend(rekeyed(old, to));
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
    /// Every version as it is stored, with its ID: the keys of its metadata in the spelling on the volume, not rewritten to the
    /// logical prefix the process works with. For a check of what a writer put on a volume.
    pub fn stored_versions(&self) -> anyhow::Result<Vec<(String, XlMetaV2Version)>> {
        self.versions
            .iter()
            .map(|shallow| {
                let mut version = XlMetaV2Version::default();
                version.unmarshal_v_raw(self.meta_v, &shallow.meta)?;
                Ok((uuid::Uuid::from_bytes(shallow.header.version_id).to_string(), version))
            })
            .collect()
    }

    /// [`Self::stored_versions`] of the `xl.meta` in `buffer`, decoded from its bytes: the loader writes some old versions again
    /// (a delete marker of format 1 that carries a replication timestamp, a part index of the releases of 2024) under the prefix
    /// the process stores, so what a check of the volume reads after a load can differ from what the file holds. What is not an
    /// indexed `xl.meta` (an `xl.json` of a legacy object) is converted as the loader does.
    pub fn stored_versions_of(buffer: &[u8]) -> anyhow::Result<Vec<(String, XlMetaV2Version)>> {
        let Some(metadata) = is_indexed_meta_v2(buffer)?.0 else {
            let mut loaded = Self::default();
            loaded.load_or_convert(buffer)?;
            return loaded.stored_versions();
        };
        let (count, header_v, meta_v, versions) = decode_xl_headers(&metadata.0)?;
        let mut stored = Vec::with_capacity(count);
        decode_versions(versions, count, |_, header, meta| {
            let mut shallow = XlMetaV2ShallowVersion::default();
            shallow.header.unmarshal_v(header_v, header)?;
            let mut version = XlMetaV2Version::default();
            version.unmarshal_v_raw(meta_v, meta)?;
            stored.push((uuid::Uuid::from_bytes(shallow.header.version_id).to_string(), version));
            Ok(())
        })?;
        Ok(stored)
    }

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
