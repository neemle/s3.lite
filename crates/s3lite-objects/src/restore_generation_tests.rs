use crate::internal::http as xhttp;
use crate::object_version_revision_tests::object_info;
use crate::*;
use s3lite_ctx::Ctx;
use std::{collections::HashMap, sync::Arc};

mod bulk_deletes;
pub(crate) mod drive;
mod drive_reports;
pub(crate) mod lifecycle_policy;
mod metadata_copy;
mod metacache_listing;
mod namespace_scan;
mod object_audit;
mod object_delete;
mod object_expiry;
mod object_healing;
mod object_lookup;
mod object_metadata;
mod object_reads;
pub(super) mod object_upload;
mod overwrite_tests;
mod replica_io;
mod shard_writes;

fn drive_with(mut info: FileInfo, position: usize) -> Arc<drive::MetadataDrive> {
    info.erasure.index = info.erasure.distribution[position];
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info).unwrap();
    Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).unwrap())))
}

pub(super) fn missing_version() -> Option<Arc<dyn StorageAPI>> {
    Some(Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
}

pub(super) fn erasure_set(disks: Vec<Option<Arc<dyn StorageAPI>>>) -> ErasureObjects {
    ErasureObjects {
        set_drive_count: disks.len(),
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || disks.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

pub(super) fn erasure_set_with_version(info: &FileInfo) -> ErasureObjects {
    let disks = (0..4)
        .map(|position| {
            let drive: Arc<dyn StorageAPI> = drive_with(info.clone(), position);
            Some(drive)
        })
        .collect();
    erasure_set(disks)
}

// Four drives holding the same version whose copies disagree about the size of the part they hold.
// The parity quorum is reached; the content hash of the copies never is.
pub(super) fn diverging_part_copies(info: &FileInfo) -> ErasureObjects {
    let disks = (0..4)
        .map(|position| {
            let mut copy = info.clone();
            copy.parts[0].size = info.size + position as i64;
            let drive: Arc<dyn StorageAPI> = drive_with(copy, position);
            Some(drive)
        })
        .collect();
    erasure_set(disks)
}

pub(crate) fn erasure_set_with_storage_class(disks: Vec<Option<Arc<dyn StorageAPI>>>, parity: i32) -> ErasureObjects {
    let set = erasure_set(disks);
    let mut deps = (*set.deps).clone();
    let mut configured = crate::internal::config::storageclass::Config::default();
    configured.update(crate::internal::config::storageclass::Config::default());
    configured.standard.parity = parity;
    deps.storage_class = s3lite_ports::hubs::runtime::ConfigView::fixed(configured);
    ErasureObjects { deps: Arc::new(deps), ..set }
}

// A capacity-optimized class uses the configured parity as it stands: no upgrade for offline drives
// and no cap at half the set, so a parity of the whole set leaves no data drive.
pub(crate) fn erasure_set_capacity_class(disks: Vec<Option<Arc<dyn StorageAPI>>>, parity: i32) -> ErasureObjects {
    let set = erasure_set_with_storage_class(disks, parity);
    let mut deps = (*set.deps).clone();
    let mut configured = crate::internal::config::storageclass::Config::default();
    configured.update(crate::internal::config::storageclass::Config::default());
    configured.standard.parity = parity;
    configured.optimize = "capacity".to_string();
    deps.storage_class = s3lite_ports::hubs::runtime::ConfigView::fixed(configured);
    ErasureObjects { deps: Arc::new(deps), ..set }
}
fn address(info: &FileInfo) -> VersionRef<'_> {
    VersionRef {
        bucket: "reports",
        object: "report.csv",
        version_id: &info.version_id,
    }
}

// Four drives agree on one revision whose copies carry an erasure index outside the distribution, the
// way a copy carried over from a set of another size arrives. The revision key leaves the index out
// (object_version_revision.rs:66), so the drives do agree - and the revision is still refused: the
// quorum step asks FileInfo::is_valid (s3lite-types/cmd/storage_datatypes/file_info_impls.rs:76) for
// every copy (object_quorum.rs:194 list_object_parities), which names an index outside 1..=data+parity
// an invalid copy, so no parity is common and no revision reaches the assembly of a generation.
fn drive_with_index_outside_the_layout(info: &FileInfo) -> Arc<drive::MetadataDrive> {
    let mut stored = info.clone();
    stored.erasure.index = stored.erasure.distribution.len() + 1;
    let mut metadata = XlMetaV2::default();
    metadata.add_version(stored).unwrap();
    Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).unwrap())))
}

// A pool built with S3LITE_STORAGE_CLASS_STANDARD=EC:0 answers the metadata quorum without ever looking at
// the copies: parse_storage_class rejects only a negative parity (validate_parity.rs:39) and validate_parity
// notes that minParityDrives is 0, the value reaches the pool at pools_builder.rs:26 and every set gets it as
// default_parity_count (erasure_sets_init.rs:73). object_quorum_from_meta then returns the whole set as the
// read quorum before list_object_parities runs (object_quorum.rs:230), so a revision whose copies are not
// readable passes DriveRevisions::accepted. The assembly is what refuses it: no drive hands back a FileInfo
// that FileInfo::is_valid (file_info_impls.rs:76) accepts, so read_restore_generation fails closed with
// ReadQuorum instead of handing out a generation with no version in it.
fn erasure_set_without_parity_drives(disks: Vec<Option<Arc<dyn StorageAPI>>>) -> ErasureObjects {
    ErasureObjects { default_parity_count: 0, ..erasure_set(disks) }
}

mod restore_generation_tests;
mod restore_version_tests;
