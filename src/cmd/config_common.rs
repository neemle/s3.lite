//! PORT OF go-src/cmd/config-common.go (97 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::hash;
use crate::vendor::context::Context;
use crate::vendor::io;
use crate::vendor::net_http as http;

pub static errConfigNotFound: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("config file not found");

pub async fn readConfigWithMetadata(ctx: &Context, store: &dyn objectIO, configFile: &str, opts: ObjectOptions) -> Result<(Vec<u8>, ObjectInfo)> {
    let mut r = match store.GetObjectNInfo(ctx, minioMetaBucket, configFile, None, http::Header::default(), opts).await {
        Ok(r) => r,
        Err(err) => {
            if isErrObjectNotFound(&err) {
                return Err(anyhow!("config file not found"));
            }

            return Err(err);
        }
    };
    // defer r.Close()
    let buf = match io::ReadAll(&mut r).await {
        Ok(b) => b,
        Err(err) => {
            let _ = r.Close(); // Go ignores the returned error
            return Err(err);
        }
    };
    if buf.len() == 0 {
        let _ = r.Close(); // Go ignores the returned error
        return Err(anyhow!("config file not found"));
    }
    let oi = r.ObjInfo.clone();
    let _ = r.Close(); // Go ignores the returned error
    Ok((buf, oi))
}

// Go: ObjectLayer embeds the objectIO methods; here any ObjectLayer is usable as an objectIO.
#[async_trait::async_trait]
impl<T: ObjectLayer + ?Sized> objectIO for T {
    async fn GetObjectNInfo(&self, ctx: &tokio_util::sync::CancellationToken, bucket: &str, object: &str, rs: Option<HTTPRangeSpec>, h: http::Header, opts: ObjectOptions) -> Result<GetObjectReader> {
        let ctx = Context::from(ctx);
        ObjectLayer::GetObjectNInfo(self, &ctx, ObjectRef::new(bucket, object), ReadRequest { rs, h }, opts).await
    }
    async fn PutObject(&self, ctx: &tokio_util::sync::CancellationToken, bucket: &str, object: &str, data: &mut PutObjReader, opts: ObjectOptions) -> Result<ObjectInfo> {
        let ctx = Context::from(ctx);
        let owned = PutObjReader {
            Reader: data.Reader.take(),
            rawReader: data.rawReader.take(),
            checksumReader: data.checksumReader.take(),
            sealMD5Fn: data.sealMD5Fn.take(),
        };
        ObjectLayer::PutObject(self, &ctx, ObjectRef::new(bucket, object), owned, opts).await
    }
}

pub async fn readConfig(ctx: &Context, store: &dyn objectIO, configFile: &str) -> Result<Vec<u8>> {
    let (buf, _) = readConfigWithMetadata(ctx, store, configFile, ObjectOptions::default()).await?;
    Ok(buf)
}

#[async_trait::async_trait]
pub trait objectDeleter: Send + Sync {
    async fn DeleteObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo>;
}

#[async_trait::async_trait]
impl<T: ObjectLayer + ?Sized> objectDeleter for T {
    async fn DeleteObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        ObjectLayer::DeleteObject(self, ctx, bucket, object, opts).await
    }
}

pub async fn deleteConfig(ctx: &Context, objAPI: &dyn objectDeleter, configFile: &str) -> Result<()> {
    let r = objAPI.DeleteObject(ctx, minioMetaBucket, configFile, ObjectOptions {
        DeletePrefix: true,
        DeletePrefixObject: true, // use prefix delete on exact object (this is an optimization to avoid fan-out calls)
        ..Default::default()
    }).await;
    if let Err(err) = r {
        if isErrObjectNotFound(&err) {
            return Err(anyhow!("config file not found"));
        }
        return Err(err);
    }
    Ok(())
}

pub async fn saveConfigWithOpts(ctx: &Context, store: &dyn objectIO, configFile: &str, data: &[u8], opts: ObjectOptions) -> Result<()> {
    let hashReader = hash::NewReader(ctx, Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec())))), data.len() as i64, "", &getSHA256Hash(data), data.len() as i64)?;

    let mut putReader = NewPutObjReader(Arc::new(hashReader));
    store.PutObject(ctx, minioMetaBucket, configFile, &mut putReader, opts).await?;
    Ok(())
}

pub async fn saveConfig(ctx: &Context, store: &dyn objectIO, configFile: &str, data: &[u8]) -> Result<()> {
    saveConfigWithOpts(ctx, store, configFile, data, ObjectOptions { MaxParity: true, ..Default::default() }).await
}

pub async fn checkConfig(ctx: &Context, objAPI: &dyn ObjectLayer, configFile: &str) -> Result<()> {
    if let Err(err) = objAPI.GetObjectInfo(ctx, minioMetaBucket, configFile, ObjectOptions::default()).await {
        // Treat object not found as config not found.
        if isErrObjectNotFound(&err) {
            return Err(anyhow!("config file not found"));
        }

        return Err(err);
    }
    Ok(())
}

// Note: Arc<dyn ObjectLayer> / &dyn ObjectLayer are covered by the blanket objectIO / objectDeleter impls above.
