//! Items lowered out of `cmd/data_usage_cache/part_03_impl_size_histogram` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::object::ObjectRef;
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::readers::PutObjReader;
use s3lite_ports::ports::object::ReadRequest;
use anyhow::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

#[async_trait]
pub trait ObjectIO: Send + Sync {
    /// The system directory of the deployment the store belongs to.
    fn store_sys_dirs(&self) -> &SysDirs;
    async fn get_object_n_info(&self, ctx: &CancellationToken, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader>;
    async fn put_object(&self, ctx: &CancellationToken, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo>;
}
