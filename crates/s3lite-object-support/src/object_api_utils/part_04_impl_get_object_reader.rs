use s3lite_erasure::cmd::ReadAt;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::cfg;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::COMP_MIN_INDEX_SIZE;
use crate::COMP_PAD_ENCRYPTED;
use anyhow::Result;
use anyhow::anyhow;
use s3lite_service_core::cmd::metadata_encrypter;
use std::sync::LazyLock;
use rand::{RngExt, SeedableRng};
use s3lite_crypto::internal::crypto;
use s3lite_rt::io;
use s3lite_s2 as s2;
use anyhow::Context;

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



// compressOpts are the options for writing compressed data.
// func init(): on amd64 we have assembly and can use stronger compression.
pub static COMPRESS_OPTS: LazyLock<Vec<s2::WriterOption>> = LazyLock::new(platform_compress_options);

// On amd64 we have assembly and can use stronger compression.
#[cfg(target_arch = "x86_64")]
fn platform_compress_options() -> Vec<s2::WriterOption> {
    vec![s2::writer_better_compression()]
}

#[cfg(not(target_arch = "x86_64"))]
fn platform_compress_options() -> Vec<s2::WriterOption> {
    Vec::new()
}

// (The S2 stream aliases and constructors of the persisted listings moved with cmd/metacache-stream.go to s3lite-metacache.)

// The compressed stream of `newS2CompressStream`: the read half of the pipe plus the way to close it from elsewhere.
pub struct S2Compressed {
    pub reader: s3lite_rt::io::PipeReader,
    pub pipe: s3lite_rt::io::PipeHandle,
    pub index: Box<dyn FnMut() -> Vec<u8> + Send>,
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

// S2ReadCloser is the blocking `ReadCloser` view of an S2Compressed stream (what the object handlers hold on to).
struct S2ReadCloser {
    reader: std::sync::Mutex<s3lite_rt::io::PipeReader>,
    pipe: s3lite_rt::io::PipeHandle,
}

impl io::ReadCloser for S2ReadCloser {
    fn read_into(&self, buffer: &mut [u8]) -> Result<usize> {
        use tokio::io::AsyncReadExt;
        let mut rd = self.reader.lock().unwrap();
        Ok(s3lite_rt::block_on(rd.read(buffer))?)
    }

    fn close(&self) -> Result<()> {
        self.pipe.close();
        Ok(())
    }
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

// compressSelfTest performs a self-test to ensure that compression
// algorithms completes a roundtrip. If any algorithm
// produces an incorrect checksum it fails with a hard error.
//
// compressSelfTest tries to catch any issue in the compression implementation
// early instead of silently corrupting data.
const SELF_TEST_ERROR: &str = "compress: error on self-test";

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

