//! Items lowered out of `cmd/object_api_utils/part_04_impl_get_object_reader` so that the crates form a DAG (services split, phase A).

use crate::cmd::ObjectInfoMetaCrypt;
use anyhow::Result;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::storage::StorageAPI;
use crate::cmd::ConfigState;
use s3lite_types::cmd::DiskInfo;
use s3lite_types::cmd::DiskInfoOptions;
use s3lite_types::cmd::ObjectInfo;
use std::sync::Arc;

#[allow(async_fn_in_trait)]
pub trait ObjectInfoCompressionIndex {
    async fn compression_index_decrypt(&self, config: &'static ConfigState, input: &[u8], headers: &::http::HeaderMap) -> Result<Vec<u8>>;
}

impl ObjectInfoCompressionIndex for ObjectInfo {
    // compressionIndexDecrypt reverses compressionIndexEncrypter.
    async fn compression_index_decrypt(&self, config: &'static ConfigState, input: &[u8], headers: &::http::HeaderMap) -> Result<Vec<u8>> {
        self.metadata_decrypter(config, headers)("compression-index".to_string(), input.to_vec()).await
    }
}

// getDiskInfos returns the disk information for the provided disks.
// If a disk is nil or an error is returned the result will be nil as well.
pub async fn get_disk_infos(disks: &[Option<Arc<dyn StorageAPI>>]) -> Vec<Option<DiskInfo>> {
    let options = DiskInfoOptions::default();
    let infos = futures::future::join_all(disks.iter().map(|disk| futures::future::OptionFuture::from(disk.as_ref().map(|disk| disk.disk_info(&GLOBAL_CONTEXT, options.clone()))))).await;
    infos.into_iter().map(|info| info.and_then(Result::ok)).collect()
}
