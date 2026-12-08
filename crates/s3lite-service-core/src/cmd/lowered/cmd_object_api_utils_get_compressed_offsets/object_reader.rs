use s3lite_s2 as s2;
use crate::cmd::{
    HostPorts, part_number_to_range_spec,
};
use s3lite_types::cmd::{HTTPRangeSpec, HTTPRangeSpecMethods, ObjectInfo, PreConditionFailed};
use s3lite_ports::cmd::ObjectOptions;
use anyhow::Result;
use s3lite_crypto::internal::crypto;
use s3lite_types::reloc::readers::GetObjectReader;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::obj_reader_fn::ObjReaderFn;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::object_read_request::ObjectReadRequest;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::compressed_read::CompressedRead;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::encrypted_read::EncryptedRead;

/// The offsets of the compression block that holds the uncompressed offset `skip`, from a stored block index.
pub fn locate_in_index(stored_index: &[u8], skip: i64) -> Option<(i64, i64)> {
    let mut index = s2::Index::default();
    index.load(&s2::restore_index_headers(stored_index)).ok()?;
    index.find(skip).ok()
}

// NewGetObjectReaderFromReader sets up a GetObjectReader with a given
// reader. This ignores any object properties.
pub async fn new_get_object_reader_from_reader(
    reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>,
    oi: ObjectInfo,
    options: &ObjectOptions,
    cleanup_fns: Vec<Box<dyn FnOnce() + Send>>,
) -> Result<GetObjectReader> {
    if let Some(precondition) = options.check_precond_fn.as_ref()
        && precondition(oi.clone()).await {
            run_cleanups(cleanup_fns);
            return Err(PreConditionFailed {}.into());
        }
    Ok(GetObjectReader {
        obj_info: oi,
        reader,
        clean_up_fns: cleanup_fns,
        once: std::sync::Once::new(),
    })
}

/// Calls the cleanup functions of a reader that could not be built, the last registered first.
pub fn run_cleanups(cleanup_fns: Vec<Box<dyn FnOnce() + Send>>) {
    for cleanup in cleanup_fns.into_iter().rev() {
        cleanup();
    }
}

// block_on_sync drives a future to completion from sync code (sync-over-async bridge).
pub fn block_on_sync<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

pub fn sync_read_from<R: tokio::io::AsyncRead + Unpin + ?Sized>(reader: &mut R, buffer: &mut [u8]) -> std::io::Result<usize> {
    block_on_sync(tokio::io::AsyncReadExt::read(reader, buffer))
}

/// The reader of an object that is stored as it is read: the stored stream, as the object.
pub fn plain_reader_fn(object_info: ObjectInfo) -> ObjReaderFn {
    Box::new(move |input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, _: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>| {
        let reader = GetObjectReader { obj_info: object_info.clone(), reader: input_reader, clean_up_fns: cleanup_fns, once: std::sync::Once::new() };
        let ready: futures::future::BoxFuture<'static, Result<GetObjectReader>> = Box::pin(futures::future::ready(Ok(reader)));
        ready
    })
}

/// Whether the stored stream of the object is encrypted and whether it is compressed, as this read has to treat it.
pub fn stored_form(oi: &ObjectInfo, options: &ObjectOptions) -> Result<(bool, bool)> {
    let (_, is_encrypted) = crypto::is_encrypted(&oi.user_defined);
    let is_compressed = oi.is_compressed_ok()?;
    // if object is encrypted and it is a restore request or if NoDecryption
    // was requested, fetch content without decrypting.
    if options.transition.restore_request.is_some() || options.no_decryption {
        return Ok((false, false));
    }
    Ok((is_encrypted, is_compressed))
}

// NewGetObjectReader creates a new GetObjectReader. The cleanUpFns
// are called on Close() in FIFO order as passed in ObjReadFn(). NOTE: It is
// assumed that clean up functions do not panic (otherwise, they may
// not all run!).
//
// The reference returns (fn, off, length, err). NOTE: `rs` is Option<HTTPRangeSpec>; the
// HTTPRangeSpec methods are assumed callable on the Option (nil-receiver semantics of the
// reference).
pub async fn new_get_object_reader(
    config: HostPorts<'static>,
    mut rs: Option<HTTPRangeSpec>,
    oi: ObjectInfo,
    options: &ObjectOptions,
    headers: &::http::HeaderMap,
) -> Result<(ObjReaderFn, i64, i64)> {
    if let Some(precondition) = options.check_precond_fn.as_ref()
        && precondition(oi.clone()).await {
            return Err(PreConditionFailed {}.into());
        }

    if rs.is_none() && options.part_number > 0 {
        rs = part_number_to_range_spec(&oi, options.part_number)?;
    }

    let (is_encrypted, is_compressed) = stored_form(&oi, options)?;

    // Calculate range to read (different for encrypted/compressed objects)
    let request = ObjectReadRequest { config, object_info: &oi, range: &rs, headers, part_number: options.part_number, is_encrypted };
    if is_compressed {
        let (plan, offset, length) = CompressedRead::plan(&request).await?;
        return Ok((plan.into_reader_fn(), offset, length));
    }
    if is_encrypted {
        let (plan, offset, length) = EncryptedRead::plan(&request)?;
        return Ok((plan.into_reader_fn(), offset, length));
    }
    let (offset, length) = rs.get_offset_length(oi.size)?;
    Ok((plain_reader_fn(oi), offset, length))
}
