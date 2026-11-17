//! PORT OF go-src/cmd/xl-storage-free-version.go (110 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use uuid::Uuid;
use crate::internal::bucket::lifecycle;

pub const freeVersion: &str = "free-version";

impl xlMetaV2Object {
    // InitFreeVersion creates a free-version to track the tiered-content of j. If j has
    // no tiered content, it returns false.
    pub fn InitFreeVersion(&self, fi: FileInfo, version_unix: u64) -> (xlMetaV2Version, bool) {
        let j = self;
        if fi.SkipTierFreeVersion() {
            return (xlMetaV2Version::default(), false);
        }
        let transition_complete = j
            .MetaSys
            .get(&format!("{}{}", ReservedMetadataPrefixLower, TransitionStatus))
            .is_some_and(|status| status.as_slice() == lifecycle::TransitionComplete.as_bytes());
        if !transition_complete {
            return (xlMetaV2Version::default(), false);
        }
        let vID = match Uuid::parse_str(&fi.TierFreeVersionID()) {
            Ok(v) => v,
            Err(err) => panic!("Invalid Tier Object delete marker versionId {} {}", fi.TierFreeVersionID(), err),
        };
        let mut freeEntry = xlMetaV2Version { Type: DeleteType, WrittenByVersion: version_unix, ..Default::default() };
        freeEntry.DeleteMarker = Some(Box::new(xlMetaV2DeleteMarker {
            VersionID: *vID.as_bytes(),
            ModTime: j.ModTime, // fi.ModTime may be empty
            MetaSys: msgp::Nilable::make(),
            ..Default::default()
        }));
        j.copy_tier_keys_to_free_entry(&mut freeEntry);
        (freeEntry, true)
    }

    /// Marks the free-version delete marker and carries over the tier bookkeeping keys of this object.
    fn copy_tier_keys_to_free_entry(&self, freeEntry: &mut xlMetaV2Version) {
        let marker_sys = &mut freeEntry.DeleteMarker.as_mut().unwrap().MetaSys;
        marker_sys.insert(format!("{}{}", ReservedMetadataPrefixLower, freeVersion), Vec::new());
        let tierKey = format!("{}{}", ReservedMetadataPrefixLower, TransitionTier);
        let tierObjKey = format!("{}{}", ReservedMetadataPrefixLower, TransitionedObjectName);
        let tierObjVIDKey = format!("{}{}", ReservedMetadataPrefixLower, TransitionedVersionID);
        for (k, v) in self.MetaSys.iter() {
            if *k == tierKey || *k == tierObjKey || *k == tierObjVIDKey {
                marker_sys.insert(k.clone(), v.clone());
            }
        }
    }
}

impl xlMetaV2DeleteMarker {
    // FreeVersion returns true if j represents a free-version, false otherwise.
    pub fn FreeVersion(&self) -> bool {
        let j = self;
        sysHas(&j.MetaSys, &format!("{}{}", ReservedMetadataPrefixLower, freeVersion))
    }
}

impl xlMetaV2Version {
    // FreeVersion returns true if j represents a free-version, false otherwise.
    pub fn FreeVersion(&self) -> bool {
        let j = self;
        if j.Type == DeleteType {
            return j.DeleteMarker.as_ref().unwrap().FreeVersion();
        }
        false
    }
}

impl xlMetaV2 {
    // AddFreeVersion adds a free-version if needed for fi.VersionID version.
    // Free-version will be added if fi.VersionID has transitioned.
    pub fn AddFreeVersion(&mut self, fi: FileInfo) -> Result<()> {
        let x = self;
        let mut uv: Uuid = Uuid::nil();
        match fi.VersionID.as_str() {
            "" | nullVersionID => {}
            _ => {
                uv = Uuid::parse_str(&fi.VersionID)?;
            }
        }

        for i in 0..x.versions.len() {
            let version = &x.versions[i];
            if version.header.VersionID != *uv.as_bytes() || version.header.Type != ObjectType {
                continue;
            }
            // if uv has tiered content we add a
            // free-version to track it for asynchronous
            // deletion via scanner.
            let ver = x.getIdx(i as isize)?;

            let (freeVer, toFree) = ver.ObjectV2.as_ref().unwrap().InitFreeVersion(fi, x.settings.version_unix);
            if toFree {
                return x.addVersion(freeVer);
            }
            return Ok(());
        }
        Ok(())
    }
}
