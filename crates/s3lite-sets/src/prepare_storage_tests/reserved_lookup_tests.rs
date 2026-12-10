//! The lookup of a bucket on the drives skips the name the volume reserves for its server, and that name only.
use super::memory_drive_tests::MemoryDrive;
use crate::{admin_types, look_up_bucket_on};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::new_endpoint;
use std::sync::Arc;

#[tokio::test]
async fn only_the_reserved_name_of_the_volume_is_taken_for_present_without_a_lookup() {
    let drive: Arc<dyn StorageAPI> = Arc::new(MemoryDrive::with_endpoint(new_endpoint("/drive-a").unwrap()));
    let drives = vec![Some(drive)];
    let ctx = Ctx::background();

    let (states, _) = look_up_bucket_on(&drives, &ctx, "s3lite", Some("s3lite")).await;
    assert_eq!(states, [admin_types::DRIVE_STATE_OK], "the native volume reserves it: no volume is asked for");
    let (states, errors) = look_up_bucket_on(&drives, &ctx, "s3lite", Some("minio")).await;
    assert_ne!(states, [admin_types::DRIVE_STATE_OK], "on the volume of the other server it is a bucket that is not there");
    assert!(errors[0].is_some());
    let (states, _) = look_up_bucket_on(&drives, &ctx, "minio", Some("minio")).await;
    assert_eq!(states, [admin_types::DRIVE_STATE_OK]);
    let (_, errors) = look_up_bucket_on(&drives, &ctx, "s3lite", None).await;
    assert!(errors[0].is_some(), "a volume that reserves no name looks every name up");
}
