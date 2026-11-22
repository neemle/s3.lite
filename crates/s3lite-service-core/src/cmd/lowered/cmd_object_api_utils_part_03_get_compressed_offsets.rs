//! Items lowered out of `cmd/object_api_utils/part_03_get_compressed_offsets` so that the crates form a DAG (services split, phase A).

use crate::cmd::lowered::cmd_encryption_v1_part_03_impl_object_info::ObjectInfoEncRange;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use crate::cmd::lowered::cmd_object_api_utils_part_04_impl_get_object_reader::ObjectInfoCompressionIndex;
use crate::cmd::ConfigState;
use std::sync::Arc;
use crate::cmd::BlocksRequest;
use crate::cmd::COMP_READ_AHEAD_BUFFERS;
use crate::cmd::COMP_READ_AHEAD_BUF_SIZE;
use crate::cmd::COMP_READ_AHEAD_SIZE;
use s3lite_types::cmd::HTTPRangeSpec;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::PreConditionFailed;
use anyhow::Result;
use crate::cmd::SSEDARE_PACKAGE_BLOCK_SIZE;
use crate::cmd::SSEDARE_PACKAGE_META_SIZE;
use crate::cmd::decrypt_blocks_request_r;
use crate::cmd::get_decrypted_e_tag;
use crate::cmd::part_number_to_range_spec;
use s3lite_crypto::internal::crypto;
use crate::internal::http as xhttp;
use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_s2 as s2;
// GetObjectReader / PutObjReader (moved down into s3lite-types, W3 relocation R2).
pub use s3lite_types::reloc::readers::{GetObjectReader, new_put_obj_reader, PutObjReader, SealMD5CurrFn, seal_e_tag, seal_e_tag_fn};

/// Where a ranged read of a compressed object starts: in the stored (compressed) stream and in the decompressed one.
#[derive(Default)]
pub struct CompressedStart {
    pub compressed_offset: i64,
    pub part_skip: i64,
    pub first_part_index: usize,
    pub decrypt_skip: i64,
    pub sequence_number: u32,
}

/// The offsets of the compression block that holds the uncompressed offset `skip`, from a stored block index.
pub(crate) fn locate_in_index(stored_index: &[u8], skip: i64) -> Option<(i64, i64)> {
    let mut index = s2::Index::default();
    index.load(&s2::restore_index_headers(stored_index)).ok()?;
    index.find(skip).ok()
}

impl CompressedStart {
    // Returns the compressed offset which should be skipped.
    // If encrypted offsets are adjusted for encrypted block headers/trailers.
    // Since de-compression is after decryption encryption overhead is only added to compressedOffset.
    // `decrypt_headers` is Some(request headers) when the stored part index is encrypted and must be decrypted
    // (awaited) before use, None when the index is stored in the clear.
    pub async fn locate(config: &'static ConfigState, oi: &ObjectInfo, offset: i64, decrypt_headers: Option<&::http::HeaderMap>) -> CompressedStart {
        let mut start = CompressedStart::default();
        let mut cumulative_actual_size: i64 = 0;
        let mut skip_length: i64 = 0;
        for (part_index, part) in oi.parts.iter().enumerate() {
            cumulative_actual_size += part.actual_size;
            if cumulative_actual_size > offset {
                start.first_part_index = part_index;
                skip_length = cumulative_actual_size - part.actual_size;
                break;
            }
            start.compressed_offset += part.size;
        }
        start.part_skip = offset - skip_length;

        // Load index and skip more if feasible.
        if start.part_skip > 0
            && let Some(part) = oi.parts.get(start.first_part_index)
            && !part.index.is_empty()
        {
            start.skip_with_index(config, oi, &part.index, decrypt_headers).await;
        }
        start
    }

    /// Moves the start to the compression block that holds the part skip, as far as the stored index tells.
    pub(crate) async fn skip_with_index(&mut self, config: &'static ConfigState, oi: &ObjectInfo, stored_index: &[u8], decrypt_headers: Option<&::http::HeaderMap>) {
        let (_, is_encrypted) = crypto::is_encrypted(&oi.user_defined);
        if !is_encrypted {
            if let Some((compressed_block, uncompressed_block)) = locate_in_index(stored_index, self.part_skip) {
                self.compressed_offset += compressed_block;
                self.part_skip -= uncompressed_block;
            }
            return;
        }
        let decrypted_index = match decrypt_headers {
            Some(headers) => oi.compression_index_decrypt(config, stored_index, headers).await,
            None => Ok(stored_index.to_vec()),
        };
        let Ok(index) = decrypted_index else { return };
        if let Some((compressed_block, uncompressed_block)) = locate_in_index(&index, self.part_skip) {
            // Encrypted.
            const SSE_DARE_ENC_PACKAGE_BLOCK_SIZE: i64 = SSEDARE_PACKAGE_BLOCK_SIZE + SSEDARE_PACKAGE_META_SIZE;
            // Number of full blocks in skipped area
            self.sequence_number = (compressed_block / SSEDARE_PACKAGE_BLOCK_SIZE) as u32;
            // Skip this many inside a decrypted block to get to compression block start
            self.decrypt_skip = compressed_block % SSEDARE_PACKAGE_BLOCK_SIZE;
            // Skip this number of full blocks.
            self.compressed_offset += (compressed_block / SSEDARE_PACKAGE_BLOCK_SIZE) * SSE_DARE_ENC_PACKAGE_BLOCK_SIZE;
            // Skip this number of uncompressed bytes.
            self.part_skip -= uncompressed_block;
        }
    }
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
pub(crate) fn run_cleanups(cleanup_fns: Vec<Box<dyn FnOnce() + Send>>) {
    for cleanup in cleanup_fns.into_iter().rev() {
        cleanup();
    }
}

/// The cleanup functions of a reader that is being built: they run when the building fails, and go to the reader when it
/// succeeds.
pub(crate) struct Cleanups(Vec<Box<dyn FnOnce() + Send>>);

impl Cleanups {
    pub(crate) fn release(mut self) -> Vec<Box<dyn FnOnce() + Send>> {
        std::mem::take(&mut self.0)
    }
}

impl Drop for Cleanups {
    fn drop(&mut self) {
        run_cleanups(std::mem::take(&mut self.0));
    }
}

// ObjReaderFn is a function type that takes a reader and returns
// GetObjectReader and an error. Request headers are passed to provide
// encryption parameters. cleanupFns allow cleanup funcs to be
// registered for calling after usage of the reader.
// NOTE: the function is async (decryption setup awaits); callers must `.await` the result.
pub(crate) type ObjReaderFn = Box<
    dyn FnMut(Box<dyn tokio::io::AsyncRead + Send + Unpin>, &::http::HeaderMap, Vec<Box<dyn FnOnce() + Send>>) -> futures::future::BoxFuture<'static, Result<GetObjectReader>> + Send,
>;

// block_on_sync drives a future to completion from sync code (sync-over-async bridge).
pub fn block_on_sync<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

// SyncIoReader adapts an async io::Reader to a blocking std::io::Read (the DARE
// decrypt/skip readers are sync). Blocks the current thread while reading.
pub struct SyncIoReader(pub Box<dyn tokio::io::AsyncRead + Send + Unpin>);

pub fn sync_read_from<R: tokio::io::AsyncRead + Unpin + ?Sized>(reader: &mut R, buffer: &mut [u8]) -> std::io::Result<usize> {
    block_on_sync(tokio::io::AsyncReadExt::read(reader, buffer))
}

impl std::io::Read for SyncIoReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        sync_read_from(&mut *self.0, buffer)
    }
}

/// What a read of one object needs to know to pick its reader.
pub(crate) struct ObjectReadRequest<'a> {
    pub config: &'static ConfigState,
    pub object_info: &'a ObjectInfo,
    pub range: &'a Option<HTTPRangeSpec>,
    pub headers: &'a ::http::HeaderMap,
    pub part_number: i32,
    pub is_encrypted: bool,
}

/// Where the decrypter of a read starts: the block sequence number and the index of the first part.
#[derive(Clone, Copy)]
pub(crate) struct DecryptStart {
    pub sequence_number: u32,
    pub first_part: usize,
}

impl DecryptStart {
    /// Attaches the decrypter on the reader of the stored stream.
    pub(crate) async fn attach(self, config: &'static ConfigState, input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, oi: &ObjectInfo) -> Result<Box<dyn std::io::Read + Send>> {
        let copy_source = !headers
            .get(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("").is_empty();
        decrypt_blocks_request_r(config, Box::new(SyncIoReader(input_reader)), headers, BlocksRequest { seq_number: self.sequence_number, part_start: self.first_part, object_info: oi, copy_source }).await
    }
}

/// The read of a compressed object (decrypting first when it is encrypted as well).
pub(crate) struct CompressedRead {
    pub config: &'static ConfigState,
    pub object_info: ObjectInfo,
    pub is_encrypted: bool,
    pub decrypt_start: DecryptStart,
    pub decrypt_skip: i64,
    pub stored_offset: i64,
    pub decompressed_offset: i64,
    pub decompressed_length: i64,
    /// The read does not start at the beginning of the object.
    pub mid_stream: bool,
}

impl CompressedRead {
    /// The plan of the read next to the offset and length of the stored stream it needs.
    pub(crate) async fn plan(request: &ObjectReadRequest<'_>) -> Result<(CompressedRead, i64, i64)> {
        let object_info = request.object_info;
        // firstPart is an index to Parts slice,
        // make sure that PartNumber uses the
        // index value properly.
        let first_part = if request.part_number > 0 { (request.part_number - 1) as usize } else { 0 };

        // If compressed, we start from the beginning of the part.
        // Read the decompressed size from the meta.json.
        let actual_size = object_info.get_actual_size()?;
        let mut plan = CompressedRead {
            config: request.config,
            object_info: object_info.clone(),
            is_encrypted: request.is_encrypted,
            decrypt_start: DecryptStart { sequence_number: 0, first_part },
            decrypt_skip: 0,
            stored_offset: 0,
            decompressed_offset: 0,
            decompressed_length: actual_size,
            mid_stream: false,
        };
        let mut length = object_info.size;
        if request.range.is_some() {
            length = plan.apply_range(request, actual_size).await?;
        }
        let stored_offset = plan.stored_offset;
        Ok((plan, stored_offset, length))
    }

    /// Narrows the plan to the requested range; returns the length of the stored stream it needs.
    pub(crate) async fn apply_range(&mut self, request: &ObjectReadRequest<'_>, actual_size: i64) -> Result<i64> {
        let (range_offset, range_length) = request.range.get_offset_length(actual_size)?;
        // In case of range based queries on multiparts, the offset and length are reduced.
        let decrypt_headers = request.is_encrypted.then_some(request.headers);
        let start = CompressedStart::locate(request.config, request.object_info, range_offset, decrypt_headers).await;
        self.stored_offset = start.compressed_offset;
        self.decompressed_offset = start.part_skip;
        self.decrypt_start = DecryptStart { sequence_number: start.sequence_number, first_part: start.first_part_index };
        self.decrypt_skip = start.decrypt_skip;
        self.decompressed_length = range_length;
        self.mid_stream = range_offset > 0;
        Ok(request.object_info.size - self.stored_offset)
    }

    pub(crate) fn into_reader_fn(self) -> ObjReaderFn {
        let plan = Arc::new(self);
        Box::new(move |input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>| {
            let (plan, headers) = (plan.clone(), headers.clone());
            let reader: futures::future::BoxFuture<'static, Result<GetObjectReader>> = Box::pin(async move { plan.wrap(input_reader, &headers, cleanup_fns).await });
            reader
        })
    }

    pub(crate) async fn wrap(&self, mut input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>) -> Result<GetObjectReader> {
        let cleanups = Cleanups(cleanup_fns);
        let mut object_info = self.object_info.clone();
        if self.is_encrypted {
            // Attach decrypter on inputReader
            let decrypted = self.decrypt_start.attach(self.config, input_reader, headers, &object_info).await?;
            let decrypted = if self.decrypt_skip > 0 { xioutil::new_skip_reader(decrypted, self.decrypt_skip) } else { decrypted };
            input_reader = Box::new(s3lite_rt::io::BlockingRead(decrypted));
            object_info.size = self.decompressed_length;
        }
        // Decompression reader.
        let mut reader_options: Vec<s2::ReaderOption> = Vec::new();
        if self.mid_stream {
            // We are not starting at the beginning, so ignore stream identifiers.
            reader_options.push(s2::reader_ignore_stream_identifier());
        }
        let mut s2_reader = s2::new_reader(input_reader, reader_options);
        // Apply the skipLen and limit on the decompressed stream.
        if self.decompressed_offset > 0 {
            s2_reader.skip(self.decompressed_offset)?;
        }

        let mut reader: Box<dyn tokio::io::AsyncRead + Send + Unpin> = Box::new(tokio::io::AsyncReadExt::take(s2_reader, self.decompressed_length.max(0) as u64));
        if self.decompressed_length > COMP_READ_AHEAD_SIZE {
            reader = Box::new(s3lite_rt::io::ReadAhead::spawn_async(reader, COMP_READ_AHEAD_BUFFERS, COMP_READ_AHEAD_BUF_SIZE));
        }
        object_info.size = self.decompressed_length;

        // Assemble the GetObjectReader
        Ok(GetObjectReader { obj_info: object_info, reader, clean_up_fns: cleanups.release(), once: std::sync::Once::new() })
    }
}

/// The read of an encrypted object that is not compressed.
pub(crate) struct EncryptedRead {
    pub config: &'static ConfigState,
    pub object_info: ObjectInfo,
    pub decrypt_start: DecryptStart,
    pub skip_length: i64,
    pub range_length: i64,
}

impl EncryptedRead {
    /// The plan of the read next to the offset and length of the stored stream it needs.
    pub(crate) fn plan(request: &ObjectReadRequest<'_>) -> Result<(EncryptedRead, i64, i64)> {
        let object_info = request.object_info;
        let (offset, length, skip_length, sequence_number, first_part, range_error) = object_info.get_decrypted_range(request.range.as_ref());
        if let Some(error) = range_error {
            return Err(error);
        }
        let (decrypted_size, size_error) = object_info.decrypted_size();
        if let Some(error) = size_error {
            return Err(error);
        }
        let range_length = request.range.get_length(decrypted_size)?;
        let plan = EncryptedRead { config: request.config, object_info: object_info.clone(), decrypt_start: DecryptStart { sequence_number, first_part }, skip_length, range_length };
        Ok((plan, offset, length))
    }

    // The closure performs decryption given a reader that returns the desired range of
    // encrypted bytes. The header parameter is used to provide encryption parameters.
    pub(crate) fn into_reader_fn(self) -> ObjReaderFn {
        let plan = Arc::new(self);
        Box::new(move |input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>| {
            let (plan, headers) = (plan.clone(), headers.clone());
            let reader: futures::future::BoxFuture<'static, Result<GetObjectReader>> = Box::pin(async move { plan.wrap(input_reader, &headers, cleanup_fns).await });
            reader
        })
    }

    pub(crate) async fn wrap(&self, input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>) -> Result<GetObjectReader> {
        let cleanups = Cleanups(cleanup_fns);
        let mut object_info = self.object_info.clone();
        // Attach decrypter on inputReader
        let decrypted = self.decrypt_start.attach(self.config, input_reader, headers, &object_info).await?;
        object_info.e_tag = get_decrypted_e_tag(self.config, headers, &object_info, false).await;

        // Apply the skipLen and limit on the decrypted stream
        let reader: Box<dyn tokio::io::AsyncRead + Send + Unpin> =
            Box::new(s3lite_rt::io::BlockingRead(std::io::Read::take(xioutil::new_skip_reader(decrypted, self.skip_length), self.range_length.max(0) as u64)));

        // Assemble the GetObjectReader
        Ok(GetObjectReader { obj_info: object_info, reader, clean_up_fns: cleanups.release(), once: std::sync::Once::new() })
    }
}

/// The reader of an object that is stored as it is read: the stored stream, as the object.
pub(crate) fn plain_reader_fn(object_info: ObjectInfo) -> ObjReaderFn {
    Box::new(move |input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, _: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>| {
        let reader = GetObjectReader { obj_info: object_info.clone(), reader: input_reader, clean_up_fns: cleanup_fns, once: std::sync::Once::new() };
        let ready: futures::future::BoxFuture<'static, Result<GetObjectReader>> = Box::pin(futures::future::ready(Ok(reader)));
        ready
    })
}

/// Whether the stored stream of the object is encrypted and whether it is compressed, as this read has to treat it.
pub(crate) fn stored_form(oi: &ObjectInfo, options: &ObjectOptions) -> Result<(bool, bool)> {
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
// Go returns (fn, off, length, err).
// NOTE: `rs` is Option<HTTPRangeSpec>; the HTTPRangeSpec methods are assumed
// callable on the Option (nil-receiver semantics of Go).
pub(crate) async fn new_get_object_reader(
    config: &'static ConfigState,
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
