//! Items lowered out of `cmd/object_api_utils/part_04_impl_get_object_reader` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::DiskInfo;
use s3lite_types::cmd::DiskInfoOptions;
use crate::cmd::Result;
use std::sync::Arc;
use std::sync::LazyLock;
use rand::{RngExt, SeedableRng};
use s3lite_crypto::internal::crypto;
use s3lite_rt::io;
use s3lite_s2 as s2;
use anyhow::Context;

// getDiskInfos returns the disk information for the provided disks.
// If a disk is nil or an error is returned the result will be nil as well.
pub async fn get_disk_infos(disks: &[Option<Arc<dyn StorageAPI>>]) -> Vec<Option<DiskInfo>> {
    let options = DiskInfoOptions::default();
    let infos = futures::future::join_all(disks.iter().map(|disk| futures::future::OptionFuture::from(disk.as_ref().map(|disk| disk.disk_info(&GLOBAL_CONTEXT, options.clone()))))).await;
    infos.into_iter().map(|info| info.and_then(Result::ok)).collect()
}
