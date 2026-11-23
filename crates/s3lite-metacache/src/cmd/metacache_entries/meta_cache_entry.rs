use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_types::cmd::{
    FileInfo, FileInfoOpts, FileInfoRequest, FileInfoVersions, ObjectInfo, XlMetaV2,
    XlMetaV2ShallowVersion, XlMetaV2VersionHeader, get_file_info, get_file_info_versions,
    is_indexed_meta_v2, is_xl2_v1_format, merge_xlv2_versions, meta_data_pool_get,
    meta_data_pool_put,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::TIME_SENTINEL1970;
use crate::prelude::Result;
use std::sync::Arc;
use crate::cmd::support::bug_log_if;
use crate::host::MetacacheHost;
use s3lite_ctx::Ctx;
use crate::internal::bucket::versioning;
use s3lite_types::domain::types::typed_errors::RequestError;
use crate::domain::kernel::pathx;
use crate::pkg::console;
use futures::future::BoxFuture;
use tokio::sync::mpsc::{Receiver, Sender};
use crate::cmd::metacache_entries::constants::OS_MODE_DIR;
use crate::cmd::metacache_entries::listing_set::ListingSet;
use crate::cmd::metacache_entries::match_side::MatchSide;
use crate::cmd::metacache_entries::merge_entry::compare_version_lists;

// metaCacheEntry is an object or a directory within an unknown bucket.
#[derive(Clone, Default)]
pub struct MetaCacheEntry {
    // name is the full name of the object including prefixes
    pub name: String,
    // Metadata. If none is present it is not an object but only a prefix.
    // Entries without metadata will only be present in non-recursive scans.
    pub metadata: Vec<u8>,

    // listingSet marks an eligible unresolved walk entry. It is consumed by the
    // pool merger before any cache serialization or downstream filtering.
    // The engine's erasure set is opaque to the cache (an `Arc<erasureObjects>` in the root crate, see [`ListingSet`]).
    pub listing_set: Option<ListingSet>,

    // cached contains the metadata if decoded.
    pub cached: Option<Box<XlMetaV2>>,

    // Indicates the entry can be reused and only one reference to metadata is expected.
    pub reusable: bool,
}

impl MetaCacheEntry {
// isDir returns if the entry is representing a prefix directory.
    pub fn is_dir(&self) -> bool {
        self.listing_set.is_none() && self.metadata.is_empty() && self.name.ends_with(SLASH_PATH_SEPARATOR)
    }

// isObject returns if the entry is representing an object.
    pub fn is_object(&self) -> bool {
        self.listing_set.is_some() || !self.metadata.is_empty()
    }

// isObjectDir returns if the entry is representing an object/
    pub fn is_object_dir(&self) -> bool {
        (self.listing_set.is_some() || !self.metadata.is_empty()) && self.name.ends_with(SLASH_PATH_SEPARATOR)
    }

// hasPrefix returns whether an entry has a specific prefix
    pub fn has_prefix(&self, text: &str) -> bool {
        self.name.starts_with(text)
    }

// matches compares two entries of one listing round: which of them is preferred and whether they have the same
    // versions. If strict is false we allow signatures to mismatch. Entries that cannot be decoded do not match.
    pub fn matches(&mut self, other: &mut MetaCacheEntry, strict: bool) -> (MatchSide, bool) {
        // Name should match...
        if self.name != other.name {
            let preferred = if self.name < other.name { MatchSide::This } else { MatchSide::Other };
            return (preferred, false);
        }

        if other.is_dir() || self.is_dir() {
            let preferred = if self.is_dir() { MatchSide::This } else { MatchSide::Other };
            return (preferred, other.is_dir() == self.is_dir());
        }
        let (Ok(own_versions), Ok(other_versions)) = (self.xlmeta(), other.xlmeta()) else { return (MatchSide::This, false) };
        compare_version_lists(own_versions, other_versions, strict)
    }

// isInDir returns whether the entry is in the dir when considering the separator.
    pub fn is_in_dir(&self, directory: &str, separator: &str) -> bool {
        if directory.is_empty() {
            // Root
            let index = self.name.find(separator).map(|position| position as isize).unwrap_or(-1);
            return index == -1 || index == self.name.len() as isize - separator.len() as isize;
        }
        let ext = self.name.strip_prefix(directory).unwrap_or(&self.name);
        if ext.len() != self.name.len() {
            let index = ext.find(separator).map(|position| position as isize).unwrap_or(-1);
            // If separator is not found or is last entry, ok.
            return index == -1 || index == ext.len() as isize - separator.len() as isize;
        }
        false
    }

// isLatestDeletemarker returns whether the latest version is a delete marker.
    // Free versions are not versions of the object and are skipped.
    // If metadata is NOT versioned false will always be returned.
    // If v2 and UNABLE to load metadata true will be returned.
    pub fn is_latest_deletemarker(&mut self) -> bool {
        if let Some(cached) = &self.cached {
            return cached.is_latest_delete_marker();
        }
        if !is_xl2_v1_format(&self.metadata) {
            return false;
        }
        match is_indexed_meta_v2(&self.metadata) {
            Ok((Some(meta), _)) => {
                return meta.is_latest_delete_marker();
            }
            Err(_) => {
                return true;
            }
            _ => {}
        }
        // Fall back...
        let Ok(xl_meta) = self.xlmeta() else { return true };
        xl_meta.is_latest_delete_marker()
    }

// isAllFreeVersions returns if all objects are free versions.
    // If metadata is NOT versioned false will always be returned.
    // If v2 and UNABLE to load metadata true will be returned.
    pub fn is_all_free_versions(&mut self) -> bool {
        if let Some(cached) = &self.cached {
            return cached.versions.iter().all(|version| version.header.free_version());
        }
        if !is_xl2_v1_format(&self.metadata) {
            return false;
        }
        match is_indexed_meta_v2(&self.metadata) {
            Ok((Some(meta), _)) => {
                return meta.all_hidden(false);
            }
            Err(_) => {
                return true;
            }
            _ => {}
        }
        // Fall back...
        let Ok(xl_meta) = self.xlmeta() else { return true };
        xl_meta.versions.iter().all(|version| version.header.free_version())
    }

// fileInfo returns the decoded metadata.
    // If entry is a directory it is returned as that.
    // If versioned the latest version will be returned.
    pub fn file_info(&mut self, bucket: &str) -> Result<FileInfo> {
        if self.is_dir() {
            return Ok(FileInfo {
                volume: bucket.to_string(),
                name: self.name.clone(),
                mode: OS_MODE_DIR,
                ..Default::default()
            });
        }
        if let Some(cached) = &self.cached {
            if cached.versions.is_empty() {
                // This special case is needed to handle xlMeta.versions == 0
                return Ok(FileInfo {
                    volume: bucket.to_string(),
                    name: self.name.clone(),
                    deleted: true,
                    is_latest: true,
                    mod_time: TIME_SENTINEL1970.clone(),
                    ..Default::default()
                });
            }
            let request = FileInfoRequest { volume: bucket, path: &self.name, version_id: "", incl_free_vers: false, all_parts: true };
            return cached.to_file_info_for(&request);
        }
        get_file_info(&self.metadata, bucket, &self.name, "", FileInfoOpts::default())
    }

// xlmeta returns the decoded metadata.
    // This should not be called on directories.
    pub fn xlmeta(&mut self) -> Result<&mut XlMetaV2> {
        if self.is_dir() {
            return Err(anyhow::Error::new(StorageError::FileNotFound));
        }
        if self.cached.is_none() {
            if self.metadata.is_empty() {
                // only happens if the entry is not found.
                return Err(anyhow::Error::new(StorageError::FileNotFound));
            }
            let mut xl = XlMetaV2::default();
            xl.load_or_convert(&self.metadata)?;
            self.cached = Some(Box::new(xl));
        }
        Ok(self.cached.as_mut().unwrap())
    }

// fileInfoVersions returns the metadata as FileInfoVersions. The free
    // versions of deleted tiered versions are not versions of the object; they
    // are in FreeVersions.
    // If entry is a directory it is returned as that.
    pub fn file_info_versions(&mut self, bucket: &str) -> Result<FileInfoVersions> {
        self.get_file_info_versions(bucket, false)
    }

// allFileInfoVersions returns the metadata as FileInfoVersions with the free
    // versions among the versions, for healing.
    pub fn all_file_info_versions(&mut self, bucket: &str) -> Result<FileInfoVersions> {
        self.get_file_info_versions(bucket, true)
    }

pub fn get_file_info_versions(&mut self, bucket: &str, incl_free_versions: bool) -> Result<FileInfoVersions> {
        if self.is_dir() {
            return Ok(FileInfoVersions {
                volume: bucket.to_string(),
                name: self.name.clone(),
                versions: vec![FileInfo {
                    volume: bucket.to_string(),
                    name: self.name.clone(),
                    mode: OS_MODE_DIR,
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        // Too small gains to reuse cache here.
        get_file_info_versions(&self.metadata, bucket, &self.name, incl_free_versions)
    }
}
