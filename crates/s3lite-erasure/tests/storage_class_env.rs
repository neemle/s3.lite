//! The default parity of a new deployment comes from the storage class configuration: a value the configuration refuses
//! is an error of the format initialization, not a panic. The environment is process wide, so this test binary holds
//! this one test.
#[path = "it/common.rs"]
mod common;

use crate::common::{apis, ctx, open_drives, sys};
use s3lite_erasure::cmd::{ec_drives_no_config, init_format_erasure, FormatLayout};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_storage_class_stops_the_format_of_a_new_deployment() {
    // SAFETY: this binary has one test, nothing reads the environment concurrently.
    unsafe { std::env::set_var("S3LITE_STORAGE_CLASS_STANDARD", "EC:not-a-number") };
    assert!(ec_drives_no_config(4).is_err());

    let drives = open_drives("sc-env", 4);
    let layout = FormatLayout { set_count: 1, set_drive_count: 4, deployment_id: "" };
    let result = init_format_erasure(&ctx(), &apis(&drives), &layout, &sys()).await;
    assert!(result.is_err(), "{result:?}");
    assert!(!drives[0].path(".minio.sys/format.json").exists(), "nothing was written");
}
