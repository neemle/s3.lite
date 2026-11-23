use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::erasure_healing::object_heal::disk_list::DiskList;

/// The object version a heal pass works on, with the drives and endpoints of its erasure set.
pub struct HealSubject<'a> {
    pub object: ObjectRef<'a>,
    pub version_id: &'a str,
    pub disks: DiskList,
    pub endpoints: Vec<Endpoint>,
}

impl<'a> HealSubject<'a> {
pub fn new(set: &ErasureObjects, object: ObjectRef<'a>, version_id: &'a str) -> Self {
        Self { object, version_id, disks: (set.get_disks)(), endpoints: (set.get_endpoints)() }
    }

/// The error of an object that is gone: every heal looks an object up as a version (the null version when none is named).
    pub fn not_found_error(&self) -> Error {
        StorageError::FileVersionNotFound.into()
    }
}
