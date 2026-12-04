//! The repair of one version stops before it plans a shard when the drives leave it nothing it can
//! code, and when the version it agreed on cannot be coded at all.

use crate::admin_types;
use crate::erasure_healing::object_heal::heal_subject::HealSubject;
use crate::erasure_healing::object_heal::object_heal::ObjectHeal;
use crate::object_version_revision_tests::object_info;
use crate::prelude::*;
use crate::restore_generation_tests::{drive, erasure_set};
use crate::*;
use s3lite_ctx::Ctx;

// The xl.meta of a drive holding `info` as the copy of the shard at `position`.
fn drive_holding(mut info: FileInfo, position: usize) -> Option<Arc<dyn StorageAPI>> {
    info.erasure.index = info.erasure.distribution[position];
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info).unwrap();
    Some(Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).unwrap()))) as Arc<dyn StorageAPI>)
}

#[tokio::test]
async fn a_version_whose_metadata_declares_no_block_size_is_not_repaired() {
    let mut version = object_info();
    version.erasure.block_size = 0;
    let set = erasure_set((0..4).map(|position| drive_holding(version.clone(), position)).collect());
    let ctx = Ctx::background();
    let version_id = version.version_id.clone();
    let subject = HealSubject::new(&set, ObjectRef::new("reports", "report.csv"), &version_id);
    let options = admin_types::HealOpts::default();
    let mut heal = ObjectHeal::new(&set, &ctx, subject, &options);

    let Err(exit) = heal.heal_locked(&ctx).await else {
        panic!("a coder with no block size would divide by zero, so no shard may be planned");
    };
    let crate::erasure_healing::object_heal::heal_exit::HealExit::Failed(error) = exit else {
        panic!("the repair stops with an error, it does not finish or re-place the object");
    };
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "the version names a block size no coder can use: {error:#}");
}

#[tokio::test]
async fn a_compressed_version_that_records_no_bytes_as_its_real_size_is_not_repaired() {
    let mut version = object_info();
    version.metadata.insert(format!("{}compression", RESERVED_METADATA_PREFIX), "s3lz".into());
    version.parts[0].actual_size = 0;
    let set = erasure_set((0..4).map(|position| drive_holding(version.clone(), position)).collect());
    let ctx = Ctx::background();
    let version_id = version.version_id.clone();
    let subject = HealSubject::new(&set, ObjectRef::new("reports", "report.csv"), &version_id);
    let options = admin_types::HealOpts::default();
    let mut heal = ObjectHeal::new(&set, &ctx, subject, &options);

    let Err(exit) = heal.heal_locked(&ctx).await else {
        panic!("a compressed version of four bytes cannot hold zero bytes of real content");
    };
    let crate::erasure_healing::object_heal::heal_exit::HealExit::Failed(error) = exit else {
        panic!("the repair stops with an error, it does not finish or re-place the object");
    };
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidDecompressedSize), "the real size the version records contradicts its size: {error:#}");
}

#[tokio::test]
async fn a_repair_with_no_drive_holding_a_usable_version_stops_where_the_version_is_picked() {
    let set = erasure_set((0..4).map(|_| None).collect());
    let ctx = Ctx::background();
    let subject = HealSubject::new(&set, ObjectRef::new("reports", "report.csv"), "");
    let options = admin_types::HealOpts::default();
    let mut heal = ObjectHeal::new(&set, &ctx, subject, &options);
    let copies = (0..4).map(|_| FileInfo::default()).collect();

    let Err(exit) = heal.select_latest(&ctx, copies, (0..4).map(|_| None).collect(), 2).await else {
        panic!("none of the four copies is a coded version, so there is no latest version to heal");
    };
    let crate::erasure_healing::object_heal::heal_exit::HealExit::Failed(error) = exit else {
        panic!("the repair stops with an error, it does not finish or re-place the object");
    };
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "a version no drive holds in a usable form is a quorum failure: {error:#}");
}
