//! PORT OF go-src/cmd/config-common.go (97 lines)
#![warn(unused_must_use)]
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_types::reloc::readers::GetObjectReader;
use crate::cmd::ObjectDeleter;
use crate::cmd::ObjectIO;
use crate::cmd::ConfigProbe;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::readers::PutObjReader;
use s3lite_ports::ports::object::ReadRequest;
use anyhow::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ctx::Ctx;

// ConfigError::NotFound lives in crate s3lite-etcd (re-exported by cmd::etcd).


// Go: ObjectLayer embeds the objectIO methods; here any ObjectLayer is usable as an objectIO.
#[async_trait::async_trait]
impl<T: ObjectLayer + ?Sized> ObjectIO for T {
    fn store_sys_dirs(&self) -> &SysDirs {
        ObjectLayer::sys_dirs(self)
    }
    async fn get_object_n_info(&self, ctx: &tokio_util::sync::CancellationToken, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        let ctx = Ctx::from(ctx);
        ObjectLayer::get_object_n_info(self, &ctx, object, request, options).await
    }
    async fn put_object(&self, ctx: &tokio_util::sync::CancellationToken, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        let ctx = Ctx::from(ctx);
        let owned = PutObjReader {
            reader: data.reader.take(),
            raw_reader: data.raw_reader.take(),
            checksum_reader: data.checksum_reader.take(),
            seal_md5_fn: data.seal_md5_fn.take(),
        };
        ObjectLayer::put_object(self, &ctx, object, owned, options).await
    }
}



#[async_trait::async_trait]
impl<T: ObjectLayer + ?Sized> ConfigProbe for T {
    fn probe_sys_dirs(&self) -> &SysDirs {
        ObjectLayer::sys_dirs(self)
    }
    async fn probe_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        ObjectLayer::get_object_info(self, ctx, bucket, object, options).await
    }
}

#[async_trait::async_trait]
impl<T: ObjectLayer + ?Sized> ObjectDeleter for T {
    fn store_sys_dirs(&self) -> &SysDirs {
        ObjectLayer::sys_dirs(self)
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        ObjectLayer::delete_object(self, ctx, bucket, object, options).await
    }
}





// Note: Arc<dyn ObjectLayer> / &dyn ObjectLayer are covered by the blanket objectIO / objectDeleter impls above.
