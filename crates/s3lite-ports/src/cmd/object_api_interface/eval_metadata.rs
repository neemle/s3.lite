use s3lite_types::cmd::{
    HTTPRangeSpec,
    ObjectInfo,
};
use s3lite_types::reloc::replication::ReplicateDecision;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use crate::ports::object::{
    ObjectLayer, ObjectRef, ReadRequest,
};
use crate::cmd::object_api_interface::EvalMetadataFn;
use crate::cmd::object_api_interface::ObjectOptions;
use crate::cmd::object_api_interface::GetObjectTarget;

// evalMetadataFnSync adapts a purely synchronous metadata evaluation (no awaits needed) to an EvalMetadataFn.
pub fn eval_metadata_fn_sync<F>(f: F) -> EvalMetadataFn
where
    F: Fn(&mut ObjectInfo, Option<Error>) -> (ReplicateDecision, Option<Error>) + Send + Sync + 'static,
{
    let f = Arc::new(f);
    Arc::new(move |mut oi: ObjectInfo, err: Option<Error>| -> BoxFuture<'static, (ObjectInfo, ReplicateDecision, Option<Error>)> {
        let f = f.clone();
        Box::pin(async move {
            let (dsc, new_error) = f(&mut oi, err);
            (oi, dsc, new_error)
        })
    })
}

pub async fn get_object(ctx: &Ctx, api: &dyn ObjectLayer, target: GetObjectTarget<'_>, writer: &mut (dyn tokio::io::AsyncWrite + Unpin + Send), options: ObjectOptions) -> Result<()> {
    let GetObjectTarget { bucket, object, start_offset, length, etag } = target;
    let mut header = ::http::HeaderMap::new();
    if !etag.is_empty()
        && let Ok(header_value) = ::http::HeaderValue::from_str(etag)
    {
        header.insert(::http::header::ETAG, header_value);
    }
    let range = Some(HTTPRangeSpec { start: start_offset, end: start_offset + length, ..Default::default() });

    let mut reader = api.get_object_n_info(ctx, ObjectRef::new(bucket, object), ReadRequest { rs: range, headers: header }, options).await?;
    // defer reader.Close()
    let mut buffer = vec![0u8; 32 * 1024];
    let res: Result<()> = loop {
        match tokio::io::AsyncReadExt::read(&mut reader, &mut buffer).await {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(error) = tokio::io::AsyncWriteExt::write_all(&mut *writer, &buffer[..n]).await {
                    break Err(error.into());
                }
            }
            Err(error) => break Err(error.into()),
        }
    };
    let _ = reader.close();
    res
}
