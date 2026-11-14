//! PORT OF go-src/cmd/xl-storage-free-version.go (110 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use uuid::Uuid;
use crate::internal::bucket::lifecycle;

pub const freeVersion: &str = "free-version";

impl xlMetaV2Object {
    // InitFreeVersion creates a free-version to track the tiered-content of j. If j has
    // no tiered content, it returns false.
    pub fn InitFreeVersion(&self, fi: FileInfo) -> (xlMetaV2Version, bool) {
        let j = self;
        if fi.SkipTierFreeVersion() {
            return (xlMetaV2Version::default(), false);
        }
        if let Some(status) = j.MetaSys.get(&format!("{}{}", ReservedMetadataPrefixLower, TransitionStatus)) {
            if status.as_slice() == lifecycle::TransitionComplete.as_bytes() {
                let vID = match Uuid::parse_str(&fi.TierFreeVersionID()) {
                    Ok(v) => v,
                    Err(err) => panic!("Invalid Tier Object delete marker versionId {} {}", fi.TierFreeVersionID(), err),
                };
                let mut freeEntry = xlMetaV2Version { Type: DeleteType, WrittenByVersion: globalVersionUnix.load(std::sync::atomic::Ordering::SeqCst),..Default::default() };
                freeEntry.DeleteMarker = Some(Box::new(xlMetaV2DeleteMarker {
                    VersionID: *vID.as_bytes(),
                    ModTime: j.ModTime, // fi.ModTime may be empty
                    MetaSys: msgp::Nilable::make(),
                    ..Default::default()
                }));

                freeEntry.DeleteMarker.as_mut().unwrap().MetaSys.insert(format!("{}{}", ReservedMetadataPrefixLower, freeVersion), Vec::new());
                let tierKey = format!("{}{}", ReservedMetadataPrefixLower, TransitionTier);
                let tierObjKey = format!("{}{}", ReservedMetadataPrefixLower, TransitionedObjectName);
                let tierObjVIDKey = format!("{}{}", ReservedMetadataPrefixLower, TransitionedVersionID);

                for (k, v) in j.MetaSys.iter() {
                    if *k == tierKey || *k == tierObjKey || *k == tierObjVIDKey {
                        freeEntry.DeleteMarker.as_mut().unwrap().MetaSys.insert(k.clone(), v.clone());
                    }
                }
                return (freeEntry, true);
            }
        }
        (xlMetaV2Version::default(), false)
    }
}

impl xlMetaV2DeleteMarker {
    // FreeVersion returns true if j represents a free-version, false otherwise.
    pub fn FreeVersion(&self) -> bool {
        let j = self;
        j.MetaSys.contains_key(&format!("{}{}", ReservedMetadataPrefixLower, freeVersion))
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

            let (freeVer, toFree) = ver.ObjectV2.as_ref().unwrap().InitFreeVersion(fi.clone());
            if toFree {
                return x.addVersion(freeVer);
            }
            return Ok(());
        }
        Ok(())
    }
}
