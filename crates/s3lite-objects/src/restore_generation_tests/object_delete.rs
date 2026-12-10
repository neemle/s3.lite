use super::*;
use crate::internal::bucket::replication;
use s3lite_types::reloc::replication::{ReplicateDecision, ReplicateTargetDecision};
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};

fn delete_request(version_id: &str) -> ObjectToDelete {
    ObjectToDelete {
        object_v: ObjectV {
            object_name: "report.csv".into(),
            version_id: version_id.into(),
        },
        ..Default::default()
    }
}

fn drive_holding_a_stored_marker(info: FileInfo) -> Arc<dyn StorageAPI> {
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info).unwrap();
    Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).unwrap())))
}

mod version_delete_tests;
mod version_metadata_tests;
mod delete_marker_tests;
