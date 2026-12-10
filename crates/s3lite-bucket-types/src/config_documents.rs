//! Items lowered out of `cmd/config_common` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::object::ObjectRef;
use std::sync::Arc;
use s3lite_etcd::cmd::ConfigError;
use crate::cmd::ObjectIO;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::ReadRequest;
use anyhow::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::domain::types::get_sha256_hash;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::reloc::readers::new_put_obj_reader;
use s3lite_hash::internal::hash;
use s3lite_ctx::Ctx;

/// The stored document as it is: `None` when there is no such object, and an empty document when the object is empty (which
/// [`read_config_with_metadata`] calls not found, as every reader of a document without content has to).
pub async fn read_config_object(ctx: &Ctx, store: &dyn ObjectIO, config_file: &str, options: ObjectOptions) -> Result<Option<(Vec<u8>, ObjectInfo)>> {
    let mut reader = match store.get_object_n_info(&ctx.to_token(), ObjectRef::new(store.store_sys_dirs().meta(), config_file), ReadRequest { rs: None, headers: ::http::HeaderMap::new() }, options).await {
        Ok(reader) => reader,
        Err(err) => {
            if is_err_object_not_found(&err) {
                return Ok(None);
            }

            return Err(err);
        }
    };
    // defer r.Close()
    let buffer = match s3lite_rt::io::read_all(&mut reader).await {
        Ok(data) => data,
        Err(err) => {
            let _ = reader.close();
            return Err(err.into());
        }
    };
    let oi = reader.obj_info.clone();
    let _ = reader.close();
    Ok(Some((buffer, oi)))
}

pub async fn read_config_with_metadata(ctx: &Ctx, store: &dyn ObjectIO, config_file: &str, options: ObjectOptions) -> Result<(Vec<u8>, ObjectInfo)> {
    match read_config_object(ctx, store, config_file, options).await? {
        Some((buffer, info)) if !buffer.is_empty() => Ok((buffer, info)),
        _ => Err(anyhow::Error::new(ConfigError::NotFound)),
    }
}

pub async fn read_config(ctx: &Ctx, store: &dyn ObjectIO, config_file: &str) -> Result<Vec<u8>> {
    let (buffer, _) = read_config_with_metadata(ctx, store, config_file, ObjectOptions::default()).await?;
    Ok(buffer)
}

/// What a check of a configuration asks of the store: the information of an object.
#[async_trait::async_trait]
pub trait ConfigProbe: Send + Sync {
    fn probe_sys_dirs(&self) -> &SysDirs;
    async fn probe_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo>;
}

/// What the loading, the conversion and the saving of the bucket metadata ask of the store: reads and writes of documents and their deletion.
pub trait ConfigStore: ObjectIO + ObjectDeleter {}
impl<T: ObjectIO + ObjectDeleter + ?Sized> ConfigStore for T {}

#[async_trait::async_trait]
pub trait ObjectDeleter: Send + Sync {
    fn store_sys_dirs(&self) -> &SysDirs;
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo>;
}

pub async fn delete_config(ctx: &Ctx, obj_api: &dyn ObjectDeleter, config_file: &str) -> Result<()> {
    let result = obj_api.delete_object(ctx, obj_api.store_sys_dirs().meta(), config_file, ObjectOptions {
        delete_prefix: true,
        delete_prefix_object: true, // use prefix delete on exact object (this is an optimization to avoid fan-out calls)
        ..Default::default()
    }).await;
    result.map(drop)
}

pub async fn save_config_with_opts(ctx: &Ctx, store: &dyn ObjectIO, config_file: &str, data: &[u8], options: ObjectOptions) -> Result<()> {
    let hash_reader = hash::new_reader(ctx, Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec())))), hash::Options { size: data.len() as i64, sha256_hex: get_sha256_hash(data).to_string(), actual_size: data.len() as i64, ..Default::default() });
    // The reader of a document whose size and hash are those of the document is built without failing; the two steps chain, so
    // the one failure of either has no arm of its own.
    futures::TryFutureExt::and_then(futures::future::ready(hash_reader), |hash_reader| async move {
        let mut put_reader = new_put_obj_reader(Arc::new(hash_reader));
        store.put_object(&ctx.to_token(), ObjectRef::new(store.store_sys_dirs().meta(), config_file), &mut put_reader, options).await.map(drop)
    }).await
}

pub async fn save_config(ctx: &Ctx, store: &dyn ObjectIO, config_file: &str, data: &[u8]) -> Result<()> {
    save_config_with_opts(ctx, store, config_file, data, ObjectOptions { max_parity: true, ..Default::default() }).await
}

pub async fn check_config(ctx: &Ctx, obj_api: &dyn ConfigProbe, config_file: &str) -> Result<()> {
    if let Err(err) = obj_api.probe_object_info(ctx, obj_api.probe_sys_dirs().meta(), config_file, ObjectOptions::default()).await {
        // Treat object not found as config not found.
        if is_err_object_not_found(&err) {
            return Err(anyhow::Error::new(ConfigError::NotFound));
        }

        return Err(err);
    }
    Ok(())
}
