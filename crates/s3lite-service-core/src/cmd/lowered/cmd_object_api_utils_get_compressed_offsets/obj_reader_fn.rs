use anyhow::Result;
use s3lite_types::reloc::readers::GetObjectReader;

// ObjReaderFn is a function type that takes a reader and returns
// GetObjectReader and an error. Request headers are passed to provide
// encryption parameters. cleanupFns allow cleanup funcs to be
// registered for calling after usage of the reader.
// NOTE: the function is async (decryption setup awaits); callers must `.await` the result.
pub type ObjReaderFn = Box<
    dyn FnMut(Box<dyn tokio::io::AsyncRead + Send + Unpin>, &::http::HeaderMap, Vec<Box<dyn FnOnce() + Send>>) -> futures::future::BoxFuture<'static, Result<GetObjectReader>> + Send,
>;
