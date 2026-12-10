use super::*;
use crate::admin_types::{DRIVE_STATE_CORRUPT, DRIVE_STATE_MISSING, DRIVE_STATE_OFFLINE, DRIVE_STATE_OK, HealOpts};
use crate::prelude::Result;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_ports::ports::storage::{StoragePath, VersionLoc};
use s3lite_types::cmd::endpoint::new_endpoint;

pub(super) fn set_with_endpoints() -> (ErasureObjects, Vec<Arc<drive::MetadataDrive>>) {
    let endpoints: Vec<_> = (0..4)
        .map(|index| new_endpoint(&format!("/disks/{index}")).unwrap())
        .collect();
    let drives: Vec<_> = endpoints
        .iter()
        .map(|endpoint| {
            Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_endpoint(endpoint.clone()))
        })
        .collect();
    let mut set = erasure_set(
        drives
            .iter()
            .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    set.get_endpoints = Arc::new(move || endpoints.clone());
    (set, drives)
}

async fn upload(set: &ErasureObjects) -> ObjectInfo {
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    set.put_object("reports", "report.csv", &mut object_upload::hello_body(), options)
        .await
        .unwrap()
}

async fn shard(drive: &drive::MetadataDrive, version_id: &str) -> Result<FileInfo> {
    let path = StoragePath::new("reports", "report.csv");
    let version = VersionLoc {
        origvolume: String::new(),
        path,
        version_id: version_id.into(),
    };
    let options = ReadOptions {
        read_data: true,
        ..Default::default()
    };
    drive.read_version(&Ctx::background(), version, options).await
}

/// A set over these drives that reports one endpoint per drive, as a real set does.
fn set_over(drives: &[Arc<drive::MetadataDrive>]) -> ErasureObjects {
    let endpoints: Vec<_> = (0..drives.len())
        .map(|index| new_endpoint(&format!("/disks/{index}")).unwrap())
        .collect();
    let mut set = erasure_set(
        drives
            .iter()
            .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    set.get_endpoints = Arc::new(move || endpoints.clone());
    set
}

/// A set whose every drive answers a metadata read with a corrupt xl.meta.
fn unreadable_set() -> ErasureObjects {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileCorrupt))))
        .collect();
    set_over(&drives)
}

/// An upload too large to be kept inline, so a heal writes real shard files.
async fn upload_shards(set: &ErasureObjects) -> ObjectInfo {
    use crate::internal::hash;
    use s3lite_types::reloc::readers::new_put_obj_reader;
    use std::io::Cursor;

    let body = vec![7u8; 64 * 1024];
    let promised = body.len() as i64;
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(body)))),
        hash::Options {
            size: promised,
            actual_size: promised,
            ..Default::default()
        },
    )
    .unwrap();
    set.put_object(
        "reports",
        "report.csv",
        &mut new_put_obj_reader(Arc::new(reader)),
        ObjectOptions {
            versioned: true,
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

mod healing_shard_tests;
mod directory_drive_tests;
mod heal_lock_tests;
