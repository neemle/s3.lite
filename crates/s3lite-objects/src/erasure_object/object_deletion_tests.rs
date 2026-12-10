//! What a set refuses when a lifecycle asks it to delete a prefix, and what it does instead.
use crate::erasure_object::delete_mode::DeleteMode;
use crate::erasure_object::delete_target::DeleteTarget;
use crate::erasure_object::object_deletion::ObjectDeletion;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::replication;
use crate::restore_generation_tests::drive::MetadataDrive;
use crate::internal::bucket::lifecycle;
use crate::object_version_revision_tests::object_info;
use crate::prelude::Error;
use crate::restore_generation_tests::lifecycle_policy;
use crate::restore_generation_tests::{erasure_set, erasure_set_with_version};
use crate::*;
use s3lite_time::Timestamp;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

const ALL_VERSIONS: &str =
    "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>";
const ONE_VERSION: &str = "<Expiration><Days>1</Days></Expiration>";
const TRANSITION_ONLY: &str = "<Transition><Days>1</Days><StorageClass>COLD</StorageClass></Transition>";
const TIER_OLD_VERSION: &str =
    "<NoncurrentVersionTransition><NoncurrentDays>1</NoncurrentDays><StorageClass>COLD</StorageClass></NoncurrentVersionTransition>";
const PURGED_VERSION: &str = "33333333-3333-4333-8333-333333333333";

/// A drive that answers for nothing about this object.
fn absent_drive() -> Option<Arc<dyn StorageAPI>> {
    Some(Arc::new(MetadataDrive::new(Err(StorageError::FileNotFound))))
}

/// A drive that does not even hold the bucket of the object.
fn unreadable_drive() -> Option<Arc<dyn StorageAPI>> {
    Some(Arc::new(MetadataDrive::new(Err(StorageError::VolumeNotFound))))
}

/// A lifecycle rule over the `report` prefix whose action the caller writes out.
fn rule(action: &str) -> lifecycle::Lifecycle {
    let xml = format!(
        concat!(
            "<LifecycleConfiguration><Rule><ID>expire-reports</ID><Status>Enabled</Status>",
            "<Filter><Prefix>report</Prefix></Filter>{}</Rule></LifecycleConfiguration>"
        ),
        action,
    );
    lifecycle::parse_lifecycle_config(xml.as_bytes()).unwrap()
}

fn prefix_expiry() -> ObjectOptions {
    let mut options = ObjectOptions { delete_prefix: true, ..Default::default() };
    options.expiration.expire = true;
    options
}

/// A deletion the pools handed over without an all-pools check and without rules of its own.
fn held<'a>(set: &'a ErasureObjects, options: ObjectOptions) -> ObjectDeletion<'a> {
    let storage_disks = set.get_disks();
    ObjectDeletion {
        erasure_objects: set,
        bucket: "reports",
        object: "report.csv",
        options,
        rules: None,
        storage_disks,
        checked_expiry: false,
    }
}

mod expiry_prefix_tests;
mod version_object_tests;
mod delete_version_tests;
