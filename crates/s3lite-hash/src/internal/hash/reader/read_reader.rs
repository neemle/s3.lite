use parking_lot::Mutex as PMutex;
use base64::Engine as _;
use s3lite_ctx::Ctx;
use crate::internal::hash::sha256;
use crate::internal::hash::checksum::{
    CHECKSUM_NONE, Checksum, ChecksumType, get_content_checksum, new_checksum_with_type,
};
use crate::internal::hash::errors::{
    BadDigest, ChecksumMismatch, SHA256Mismatch, SizeMismatch, SizeTooLarge, SizeTooSmall,
};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::io::Read;
use tokio::io::AsyncRead;
use sha2::digest::DynDigest;
use tokio_util::sync::CancellationToken;
use crate::internal::{etag, ioutil};
use std::collections::HashMap;
use crate::internal::hash::reader::any_reader::AnyReader;
use crate::internal::hash::reader::plain_reader::PlainReader;
use crate::internal::hash::reader::async_adapter::AsyncAdapter;
use crate::internal::hash::reader::etag_wrap_reader::EtagWrapReader;
use crate::internal::hash::reader::etag_reader::EtagReader;
use crate::internal::hash::reader::shared_any::SharedAny;
use crate::internal::hash::reader::reader::Reader;
use crate::internal::hash::reader::reader_state::ReaderState;
use crate::internal::hash::reader::options::Options;
use crate::internal::hash::reader::plain_reader2::PlainReader2;

// io.Reader over an AsyncRead: the read is polled to completion on the calling thread.
pub(super) fn read_blocking<T: AsyncRead + Unpin>(source: &mut T, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut read_buffer = tokio::io::ReadBuf::new(buffer);
    s3lite_rt::block_on(futures::future::poll_fn(|context| std::pin::Pin::new(&mut *source).poll_read(context, &mut read_buffer)))?;
    Ok(read_buffer.filled().len())
}

// NewReader returns a new Reader that wraps src and computes
// MD5 checksum of everything it reads as ETag.
//
// It also computes the SHA256 checksum of everything it reads
// if sha256Hex is not the empty string.
//
// NewReader may try merge the given size, MD5 and SHA256 values
// into src - if src is a Reader - to avoid computing the same
// checksums multiple times.
// NewReader enforces S3 compatibility strictly by ensuring caller
// does not send more content than specified size.
pub fn new_reader(ctx: &Ctx, source: Box<dyn AnyReader>, opts: Options) -> Result<Reader> {
    let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
    // return hard limited reader
    create_reader(ctx, source, &opts)
}

// decodeDigests decodes the hex encoded reference MD5 and SHA256 values.
fn decode_digests(md5_hex: &str, sha256_hex: &str) -> Result<(Vec<u8>, Vec<u8>)> {
    let Ok(md5) = hex::decode(md5_hex) else {
        return Err(Error::from(BadDigest {
            // TODO(aead): Return an error that indicates that an invalid ETag has been specified
            expected_md5: md5_hex.to_string(),
            calculated_md5: String::new(),
        }));
    };
    let Ok(sha256) = hex::decode(sha256_hex) else {
        return Err(Error::from(SHA256Mismatch {
            // TODO(aead): Return an error that indicates that an invalid Content-SHA256 has been specified
            expected_sha256: sha256_hex.to_string(),
            calculated_sha256: String::new(),
        }));
    };
    Ok((md5, sha256))
}

// checkMergeable verifies that the reference values of opts do not contradict those already held by r.
fn check_mergeable(state: &ReaderState, rsize: i64, opts: &Options, md5: &[u8], sha256: &[u8]) -> Result<()> {
    if state.bytes_read > 0 {
        return Err(anyhow!("hash: already read from hash reader"));
    }
    if state.checksum.0.len() != 0 && md5.len() != 0 && !etag::equal(&state.checksum, &etag::ETag(md5.to_vec())) {
        return Err(Error::from(BadDigest {
            expected_md5: state.checksum.string(),
            calculated_md5: opts.md5_hex.clone(),
        }));
    }
    if state.content_sha256.len() != 0 && sha256.len() != 0 && state.content_sha256 != sha256 {
        return Err(Error::from(SHA256Mismatch {
            expected_sha256: hex::encode(&state.content_sha256),
            calculated_sha256: opts.sha256_hex.clone(),
        }));
    }
    if rsize >= 0 && opts.size >= 0 && rsize != opts.size {
        return Err(Error::from(SizeMismatch { want: rsize, got: opts.size }));
    }
    Ok(())
}

// limitSource wraps the source of a merged reader into a hard size limit that keeps its ETag.
fn limit_source(state: &mut ReaderState, size: i64) {
    let old = std::mem::replace(&mut state.src, Box::new(PlainReader(Box::new(std::io::empty()))));
    let shared = Arc::new(PMutex::new(old));
    state.src = Box::new(EtagWrapReader(etag::wrap(
        Box::new(AsyncAdapter(ioutil::hard_limit_reader(Box::new(SharedAny(shared.clone())), size))),
        Some(Arc::new(SharedAny(shared))),
    )));
}

// mergeIntoHashReader merges the size, MD5 and SHA256 values of opts into an already existing Reader.
fn merge_into_hash_reader(mut taken: Reader, opts: &Options, md5: Vec<u8>, sha256: Vec<u8>) -> Result<Reader> {
    // `taken` is owned here (not yet shared), so its state is reached without locking.
    let rsize = taken.size;
    let ractual = taken.actual_size;
    let state = taken.state.get_mut();
    check_mergeable(state, rsize, opts, &md5, &sha256)?;

    // A reference the new caller does not give stays; one it gives is checked from now on.
    if !md5.is_empty() {
        state.checksum = etag::ETag(md5);
    }
    if !sha256.is_empty() {
        state.content_sha256 = sha256;
        state.sha256.get_or_insert_with(|| Box::new(sha256::new()));
    }
    if rsize < 0 && opts.size >= 0 {
        limit_source(state, opts.size);
        taken.size = opts.size;
    }
    if ractual <= 0 && opts.actual_size >= 0 {
        taken.actual_size = opts.actual_size;
    }
    Ok(taken)
}

// wrapSource wraps src into the hard size limit and the MD5 (ETag) calculation that opts ask for.
fn wrap_source(ctx: CancellationToken, source: Box<dyn AnyReader>, opts: &Options, md5: &[u8]) -> Box<dyn AnyReader> {
    if opts.size < 0 {
        if source.is_tagger() || opts.disable_md5 {
            return source;
        }
        let adapter = AsyncAdapter(PlainReader2(source));
        return Box::new(EtagReader(etag::new_reader(ctx, Box::new(adapter), etag::ETag(md5.to_vec()), &opts.force_md5)));
    }
    let is_tagger = source.is_tagger();
    let shared = Arc::new(PMutex::new(source));
    let limited = ioutil::hard_limit_reader(Box::new(SharedAny(shared.clone())), opts.size);
    if opts.disable_md5 {
        Box::new(PlainReader(limited))
    } else if is_tagger {
        Box::new(EtagWrapReader(etag::wrap(Box::new(AsyncAdapter(limited)), Some(Arc::new(SharedAny(shared))))))
    } else {
        Box::new(EtagReader(etag::new_reader(ctx, Box::new(AsyncAdapter(limited)), etag::ETag(md5.to_vec()), &opts.force_md5)))
    }
}

pub fn create_reader(ctx: CancellationToken, source: Box<dyn AnyReader>, opts: &Options) -> Result<Reader> {
    let (md5, sha256) = decode_digests(&opts.md5_hex, &opts.sha256_hex)?;

    let mut source = source;

    // Merge the size, MD5 and SHA256 values if src is a Reader.
    // The size may be set to -1 by callers if unknown.
    if let Some(taken) = source.take_hash_reader() {
        return merge_into_hash_reader(taken, opts, md5, sha256);
    }

    let source = wrap_source(ctx, source, opts, &md5);
    let mut hasher: Option<Box<dyn DynDigest + Send>> = None;
    if sha256.len() != 0 {
        hasher = Some(Box::new(sha256::new()));
    }
    Ok(Reader {
        size: opts.size,
        actual_size: opts.actual_size,
        state: PMutex::new(ReaderState {
            src: source,
            checksum: etag::ETag(md5),
            content_sha256: sha256,
            sha256: hasher,
            disable_md5: opts.disable_md5,
            bytes_read: 0,
            expected_min: 0,
            expected_max: 0,
            content_hash: Checksum::default(),
            content_hasher: None,
            server_side_checksum_type: ChecksumType::default(),
            server_side_hasher: None,
            server_side_checksum_result: None,
            trailer: None,
        }),
    })
}

// classifyRead splits the result of a read of a buffer of length plen into the number of bytes read,
// whether EOF was reached, and the error, if any.
//
// Rust signals EOF with Ok(0); Go returns n (maybe > 0) together with io.EOF.
pub(super) fn classify_read(res: std::io::Result<usize>, plen: usize) -> (usize, bool, Option<std::io::Error>) {
    match res {
        Ok(0) if plen > 0 => (0, true, None),
        Ok(n) => (n, false, None),
        Err(error) => (0, false, Some(error)),
    }
}

// mapReadError turns an ETag verification failure of the source into a BadDigest error.
pub(super) fn map_read_error(error: std::io::Error) -> std::io::Error {
    if let Some(verify_error) = error.get_ref().and_then(|x| x.downcast_ref::<etag::VerifyError>()) {
        return std::io::Error::other(BadDigest {
            expected_md5: verify_error.expected.string(),
            calculated_md5: verify_error.computed.string(),
        });
    }
    error
}
