//! PORT OF go-src/cmd/config-common.go (97 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::hash;
use s3lite_ctx::Ctx;

// ConfigError::NotFound lives in crate s3lite-etcd (re-exported by cmd::etcd).

pub(crate) async fn read_config_with_metadata(ctx: &Ctx, store: &dyn ObjectIO, config_file: &str, options: ObjectOptions) -> Result<(Vec<u8>, ObjectInfo)> {
    let mut reader = match store.get_object_n_info(&ctx.to_token(), ObjectRef::new(store.store_sys_dirs().meta(), config_file), ReadRequest { rs: None, headers: ::http::HeaderMap::new() }, options).await {
        Ok(reader) => reader,
        Err(err) => {
            if is_err_object_not_found(&err) {
                return Err(anyhow::Error::new(ConfigError::NotFound));
            }

            return Err(err);
        }
    };
    // defer r.Close()
    let buffer = match s3lite_rt::io::read_all(&mut reader).await {
        Ok(data) => data,
        Err(err) => {
            let _ = reader.close(); // Go ignores the returned error
            return Err(err.into());
        }
    };
    if buffer.is_empty() {
        let _ = reader.close(); // Go ignores the returned error
        return Err(anyhow::Error::new(ConfigError::NotFound));
    }
    let oi = reader.obj_info.clone();
    let _ = reader.close(); // Go ignores the returned error
    Ok((buffer, oi))
}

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

pub(crate) async fn read_config(ctx: &Ctx, store: &dyn ObjectIO, config_file: &str) -> Result<Vec<u8>> {
    let (buffer, _) = read_config_with_metadata(ctx, store, config_file, ObjectOptions::default()).await?;
    Ok(buffer)
}

#[async_trait::async_trait]
pub trait ObjectDeleter: Send + Sync {
    fn store_sys_dirs(&self) -> &SysDirs;
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo>;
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

pub(crate) async fn delete_config(ctx: &Ctx, obj_api: &dyn ObjectDeleter, config_file: &str) -> Result<()> {
    let result = obj_api.delete_object(ctx, obj_api.store_sys_dirs().meta(), config_file, ObjectOptions {
        delete_prefix: true,
        delete_prefix_object: true, // use prefix delete on exact object (this is an optimization to avoid fan-out calls)
        ..Default::default()
    }).await;
    if let Err(err) = result {
        if is_err_object_not_found(&err) {
            return Err(anyhow::Error::new(ConfigError::NotFound));
        }
        return Err(err);
    }
    Ok(())
}

pub(crate) async fn save_config_with_opts(ctx: &Ctx, store: &dyn ObjectIO, config_file: &str, data: &[u8], options: ObjectOptions) -> Result<()> {
    let hash_reader = hash::new_reader(ctx, Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec())))), hash::Options { size: data.len() as i64, sha256_hex: get_sha256_hash(data).to_string(), actual_size: data.len() as i64, ..Default::default() })?;

    let mut put_reader = new_put_obj_reader(Arc::new(hash_reader));
    store.put_object(&ctx.to_token(), ObjectRef::new(store.store_sys_dirs().meta(), config_file), &mut put_reader, options).await?;
    Ok(())
}

pub(crate) async fn save_config(ctx: &Ctx, store: &dyn ObjectIO, config_file: &str, data: &[u8]) -> Result<()> {
    save_config_with_opts(ctx, store, config_file, data, ObjectOptions { max_parity: true, ..Default::default() }).await
}

pub(crate) async fn check_config(ctx: &Ctx, obj_api: &dyn ObjectLayer, config_file: &str) -> Result<()> {
    if let Err(err) = obj_api.get_object_info(ctx, obj_api.sys_dirs().meta(), config_file, ObjectOptions::default()).await {
        // Treat object not found as config not found.
        if is_err_object_not_found(&err) {
            return Err(anyhow::Error::new(ConfigError::NotFound));
        }

        return Err(err);
    }
    Ok(())
}

// Note: Arc<dyn ObjectLayer> / &dyn ObjectLayer are covered by the blanket objectIO / objectDeleter impls above.
