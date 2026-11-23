use crate::*;
use s3lite_service_core::internal::http as xhttp;
use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_s2 as s2;
use s3lite_types::reloc::misc::{
    MPART_META_PREFIX, ROLLBACK_ID_KEY, clean_metadata, clean_metadata_keys, extract_e_tag,
    must_get_uuid, must_get_uuid_bytes, remove_standard_storage_class,
};
use s3lite_kernel::domain::kernel::objnames::{
    SLASH_SEPARATOR, SLASH_SEPARATOR_CHAR, has_suffix, is_valid_object_name,
    is_valid_object_prefix, retain_slash,
};
use s3lite_kernel::domain::kernel::pathjoin::{has_suffix_byte, path_join};
use s3lite_crypto::internal::crypto::Type;
use s3lite_service_core::cmd::{
    STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES, STANDARD_EXCLUDE_COMPRESS_EXTENSIONS,
    metadata_encrypter, sync_read_from,
};
use s3lite_config::internal::config::compress;
use s3lite_etcd::internal::config::dns;
use s3lite_crypto::internal::crypto;
use s3lite_kernel::domain::kernel::{net, wildcard};
use anyhow::{Context, Result, anyhow};
use s3lite_types::reloc::readers::{
    GetObjectReader, PutObjReader, SealMD5CurrFn, new_put_obj_reader, seal_e_tag, seal_e_tag_fn,
};
use std::sync::LazyLock;
use rand::{RngExt, SeedableRng};
use s3lite_rt::io;
use crate::object_api_utils::constants::{COMPRESS_OPTS, COMP_MIN_INDEX_SIZE, COMP_PAD_ENCRYPTED, SELF_TEST_ERROR};
use crate::object_api_utils::s2_compressed::S2Compressed;
use crate::object_api_utils::s2_read_closer::S2ReadCloser;

// returns a slice of hosts by reading a slice of DNS records
pub fn get_hosts_slice(records: &[dns::SrvRecord]) -> Vec<String> {
    let mut hosts: Vec<String> = vec![String::new(); records.len()];
    for (i, record) in records.iter().enumerate() {
        // NOTE: Go does string(r.Port) (rune conversion); we use the decimal port.
        hosts[i] = net::join_host_port(&record.host, &record.port.as_ref().map_or_default(std::string::ToString::to_string));
    }
    hosts
}

// Disabling compression for encrypted enabled requests.
// Using compression and encryption together enables room for side channel attacks.
// Eliminate non-compressible objects by extensions/content-types.
pub fn is_compressible(config: HostPorts<'_>, header: &::http::HeaderMap, object: &str) -> bool {
    let compress = config.compress.snapshot().clone();

    !exclude_for_compression(header, object, &compress)
}

// Eliminate the non-compressible objects.
pub(crate) fn exclude_for_compression(header: &::http::HeaderMap, object: &str, cfg: &compress::Config) -> bool {
    let obj_str = object;
    let content_type = header
        .get(xhttp::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !cfg.enabled {
        return true;
    }

    // SSE-C replication sends raw ciphertext without compression metadata.
    // Exclude new SSE-C data from compression; other modes follow allow_encryption.
    if crypto::SSEC.is_requested(header) || (crypto::requested(header) && !cfg.allow_encrypted) {
        return true;
    }

    // We strictly disable compression for standard extensions/content-types (`compressed`).
    if has_string_suffix_in_slice(obj_str, &STANDARD_EXCLUDE_COMPRESS_EXTENSIONS)
        || has_pattern(&STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES, content_type)
    {
        return true;
    }

    // Filter compression includes.
    if cfg.extensions.is_empty() && cfg.mime_types.is_empty() {
        // Nothing to filter, include everything.
        return false;
    }

    if !cfg.extensions.is_empty() && has_string_suffix_in_slice(obj_str, &cfg.extensions) {
        // Matched an extension to compress, do not exclude.
        return false;
    }

    if !cfg.mime_types.is_empty() && has_pattern(&cfg.mime_types, content_type) {
        // Matched an MIME type to compress, do not exclude.
        return false;
    }

    // Did not match any inclusion filters, exclude from compression.
    true
}

// Utility which returns if a string is present in the list.
// Comparison is case insensitive. Explicit short-circuit if
// the list contains the wildcard "*".
pub(crate) fn has_string_suffix_in_slice<S: AsRef<str>>(str: &str, list: &[S]) -> bool {
    let str = str.to_lowercase();
    for item in list.iter() {
        let item = item.as_ref();
        if item == "*" {
            return true;
        }

        if str.ends_with(&item.to_lowercase()) {
            return true;
        }
    }
    false
}

// Returns true if any of the given wildcard patterns match the matchStr.
pub(crate) fn has_pattern<S: AsRef<str>>(patterns: &[S], match_str: &str) -> bool {
    for pattern in patterns.iter() {
        let ok = wildcard::match_simple(pattern.as_ref(), match_str);
        if ok {
            return true;
        }
    }
    false
}

// compressionIndexEncrypter returns a function that will read data from input,
// encrypt it using the provided key and return the result.
pub fn compression_index_encrypter(
    key: crypto::ObjectKey,
    mut input: Box<dyn FnMut() -> Vec<u8> + Send>,
) -> Box<dyn FnMut() -> Vec<u8> + Send> {
    let mut data: Vec<u8> = Vec::new();
    let mut fetched = false;
    Box::new(move || {
        if !fetched {
            data = input();
            fetched = true;
        }
        metadata_encrypter(key)("compression-index", &data)
    })
}

// On amd64 we have assembly and can use stronger compression.
#[cfg(target_arch = "x86_64")]
pub(super) fn platform_compress_options() -> Vec<s2::WriterOption> {
    vec![s2::writer_better_compression()]
}

#[cfg(not(target_arch = "x86_64"))]
pub(super) fn platform_compress_options() -> Vec<s2::WriterOption> {
    Vec::new()
}

// newS2CompressStream compresses what is read from `r` on a background task and returns the compressed bytes as a
// pipe (the compressor fails the pipe when `r` fails or fewer than `on` bytes arrive).
//
// input 'on' is always recommended such that this function works
// properly, because we do not wish to create an object even if
// client closed the stream prematurely.
pub fn new_s2_compress_stream(reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, on: i64, encrypted: bool) -> S2Compressed {
    let (pr, pw) = s3lite_rt::io::pipe(8);
    let finisher = pw.finisher();
    let mut comp = s2::new_writer(pw, compress_writer_options(encrypted));
    let (index_ch_tx, index_ch_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(1);
    let mut reader = reader;
    tokio::spawn(async move {
        // the index sender is dropped on exit (xioutil.SafeClose(indexCh))
        let res = compress_stream(&mut comp, &mut *reader, on, &index_ch_tx).await;
        finisher.finish(res.err().map(s3lite_errkit::Shared::into_io)).await;
    });
    let mut got_idx: Option<Vec<u8>> = None;
    let index = Box::new(move || {
        if let Some(index) = got_idx.as_ref() {
            return index.clone();
        }
        // Will get index or nil if closed.
        let received = index_ch_rx.recv().unwrap_or_default();
        got_idx = Some(received.clone());
        received
    });
    S2Compressed { pipe: pr.handle(), reader: pr, index }
}

fn compress_writer_options(encrypted: bool) -> Vec<s2::WriterOption> {
    if !encrypted {
        return COMPRESS_OPTS.clone();
    }
    // The values used for padding are not a security concern,
    // but we choose pseudo-random numbers instead of just zeros.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64);
    let mut options = vec![s2::writer_padding(COMP_PAD_ENCRYPTED), s2::writer_padding_seed(seed)];
    options.extend(COMPRESS_OPTS.iter().cloned());
    options
}

// compressStream runs the compressor over the whole input; the index goes to `index` when one was generated.
async fn compress_stream(comp: &mut s2::Writer, reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin), on: i64, index: &std::sync::mpsc::SyncSender<Vec<u8>>) -> Result<()> {
    let cn = match comp.copy_from(reader).await {
        Ok(cn) => cn,
        Err(error) => {
            let _ = comp.close().await; // Go ignores the returned error
            return Err(error);
        }
    };
    if on > 0 && on != cn {
        // if client didn't sent all data
        // from the client verify here.
        let _ = comp.close().await; // Go ignores the returned error
        return Err(IncompleteBody { ..Default::default() }.into());
    }
    // Close the stream.
    // If more than compMinIndexSize was written, generate index.
    if cn > COMP_MIN_INDEX_SIZE {
        let (idx, res) = comp.close_index().await;
        let _ = index.send(s2::remove_index_headers(&idx));
        return res;
    }
    comp.close().await
}

// newS2CompressReader is newS2CompressStream as a blocking ReadCloser; Close ends the compression of an incomplete
// stream and releases its resources.
pub fn new_s2_compress_reader(
    reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>,
    on: i64,
    encrypted: bool,
) -> (Box<dyn io::ReadCloser>, Box<dyn FnMut() -> Vec<u8> + Send>) {
    let S2Compressed { reader, pipe, index } = new_s2_compress_stream(reader, on, encrypted);
    (Box::new(S2ReadCloser { reader: std::sync::Mutex::new(reader), pipe }), index)
}

pub async fn compress_self_test() -> Result<()> {
    // 4 MB block.
    // Approx runtime ~30ms
    let mut data = vec![0u8; 4 << 20];
    let mut rng = rand::rngs::StdRng::seed_from_u64(0);
    for i in 0..data.len() {
        // Generate compressible stream...
        data[i] = (rng.random::<u64>() & 3) as u8;
    }
    const SKIP: usize = (2 << 20) + 511;
    let mut stream = new_s2_compress_stream(Box::new(std::io::Cursor::new(data.clone())), data.len() as i64, true);
    let bytes = s3lite_rt::io::read_all(&mut stream.reader).await.context(SELF_TEST_ERROR);
    stream.pipe.close();
    // Decompression reader.
    let mut s2_reader = s2::new_reader(Box::new(std::io::Cursor::new(bytes?)), Vec::new());
    // Apply the skipLen on the decompressed stream.
    s2_reader.skip(SKIP as i64).context(SELF_TEST_ERROR)?;
    let got = s3lite_rt::io::read_all(&mut s2_reader).await.context(SELF_TEST_ERROR);
    check_roundtrip(&got?, &data[SKIP..])
}

/// The decompressed bytes must be what was compressed.
pub(crate) fn check_roundtrip(got: &[u8], expected: &[u8]) -> Result<()> {
    if got != expected {
        return Err(anyhow!("compress: self-test roundtrip mismatch."));
    }
    Ok(())
}
