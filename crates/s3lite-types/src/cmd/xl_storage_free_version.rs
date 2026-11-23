//! PORT OF go-src/cmd/xl-storage-free-version.go (110 lines)
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, OBJECT_TYPE, XlMetaV2, XlMetaV2DeleteMarker, XlMetaV2Object, XlMetaV2Version,
    sys_has,
};
use crate::prelude::Result;
use crate::reloc::ilm::{TRANSITIONED_OBJECT_NAME, TRANSITIONED_VERSION_ID, TRANSITION_STATUS, TRANSITION_TIER};
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::reloc::usage_cache::msgp;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use uuid::Uuid;
use crate::internal::bucket::lifecycle;

pub(crate) const FREE_VERSION: &str = "free-version";

impl XlMetaV2Object {
    // InitFreeVersion creates a free-version to track the tiered-content of j. If j has
    // no tiered content, it returns false.
    pub(crate) fn init_free_version(&self, file_info: FileInfo, version_unix: u64) -> (XlMetaV2Version, bool) {
        let j = self;
        if file_info.skip_tier_free_version() {
            return (XlMetaV2Version::default(), false);
        }
        let transition_complete = j
            .meta_sys
            .get(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TRANSITION_STATUS))
            .is_some_and(|status| status.as_slice() == lifecycle::TRANSITION_COMPLETE.as_bytes());
        if !transition_complete {
            return (XlMetaV2Version::default(), false);
        }
        let v_id = match Uuid::parse_str(&file_info.tier_free_version_id()) {
            Ok(value) => value,
            Err(error) => panic!("Invalid Tier Object delete marker versionId {} {}", file_info.tier_free_version_id(), error),
        };
        let mut free_entry = XlMetaV2Version { type_: DELETE_TYPE, written_by_version: version_unix, ..Default::default() };
        free_entry.delete_marker = Some(Box::new(XlMetaV2DeleteMarker {
            version_id: *v_id.as_bytes(),
            mod_time: j.mod_time, // fi.ModTime may be empty
            meta_sys: msgp::Nilable::make(),
            ..Default::default()
        }));
        j.copy_tier_keys_to_free_entry(&mut free_entry);
        (free_entry, true)
    }

    /// Marks the free-version delete marker and carries over the tier bookkeeping keys of this object.
    fn copy_tier_keys_to_free_entry(&self, free_entry: &mut XlMetaV2Version) {
        let marker_sys = &mut free_entry.delete_marker.as_mut().unwrap().meta_sys;
        marker_sys.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, FREE_VERSION), Vec::new());
        let tier_key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TRANSITION_TIER);
        let tier_obj_key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TRANSITIONED_OBJECT_NAME);
        let tier_obj_vid_key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TRANSITIONED_VERSION_ID);
        for (k, value) in self.meta_sys.iter() {
            if *k == tier_key || *k == tier_obj_key || *k == tier_obj_vid_key {
                marker_sys.insert(k.clone(), value.clone());
            }
        }
    }
}

impl XlMetaV2DeleteMarker {
    // FreeVersion returns true if j represents a free-version, false otherwise.
    pub fn free_version(&self) -> bool {
        let j = self;
        sys_has(&j.meta_sys, &format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, FREE_VERSION))
    }
}

impl XlMetaV2Version {
    // FreeVersion returns true if j represents a free-version, false otherwise.
    pub fn free_version(&self) -> bool {
        let j = self;
        if j.type_ == DELETE_TYPE {
            return j.delete_marker.as_ref().unwrap().free_version();
        }
        false
    }
}

impl XlMetaV2 {
    // AddFreeVersion adds a free-version if needed for fi.VersionID version.
    // Free-version will be added if fi.VersionID has transitioned.
    pub fn add_free_version(&mut self, file_info: FileInfo) -> Result<()> {
        let x = self;
        let mut uv: Uuid = Uuid::nil();
        match file_info.version_id.as_str() {
            "" | NULL_VERSION_ID => {}
            _ => {
                uv = Uuid::parse_str(&file_info.version_id)?;
            }
        }

        for i in 0..x.versions.len() {
            let version = &x.versions[i];
            if version.header.version_id != *uv.as_bytes() || version.header.type_ != OBJECT_TYPE {
                continue;
            }
            // if uv has tiered content we add a
            // free-version to track it for asynchronous
            // deletion via scanner.
            let ver = x.get_idx(i as isize)?;

            let (free_ver, to_free) = ver.object_v2.as_ref().unwrap().init_free_version(file_info, x.settings.version_unix);
            if to_free {
                return x.insert_version(free_ver);
            }
            return Ok(());
        }
        Ok(())
    }
}
