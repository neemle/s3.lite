//! PORT OF go-src/cmd/untar.go (278 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use std::io::Read;
use std::sync::LazyLock;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "archive/tar", "bufio", "bytes", "context", "errors", "fmt", "io", "io/fs", "os", "path",
// "runtime", "sync", "time"
// "github.com/cosnicolaou/pbzip2"
// "github.com/klauspost/compress/s2"
// "github.com/klauspost/compress/zstd"
// gzip "github.com/klauspost/pgzip"
// xioutil "internal/ioutil"
// "github.com/pierrec/lz4/v4"
use crate::internal::ioutil as xioutil;
use crate::vendor::errors;
use crate::domain::kernel::pathx;
use s3lite_s2 as s2;
use s3lite_ctx::Ctx;


// detect reports the compression format announced by the magic bytes at the start of a stream.
pub fn detect(head: &[u8]) -> format {
    if head.len() < 4 {
        return format::formatUnknown;
    }
    for f in magicHeaders.iter() {
        if f.header == &head[..f.header.len()] {
            return f.f;
        }
    }
    format::formatUnknown
}

// peekMagic reads up to four leading bytes (fewer at end of stream) and returns them together with a reader
// that replays them in front of the rest of the stream.
fn peekMagic(mut r: Box<dyn Read + Send>) -> std::io::Result<(format, impl Read + Send)> {
    let mut head = [0u8; 4];
    let mut n = 0;
    while n < head.len() {
        match r.read(&mut head[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok((detect(&head[..n]), std::io::Cursor::new(head[..n].to_vec()).chain(r)))
}

//go:generate stringer -type=format -trimprefix=format $GOFILE
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i64)]
pub enum format {
    #[default]
    formatUnknown = 0,
    formatGzip,
    formatZstd,
    formatLZ4,
    formatS2,
    formatBZ2,
}
pub use self::format::*;

impl std::fmt::Display for format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

pub struct magicHeader {
    pub header: &'static [u8],
    pub f: format,
}

pub static magicHeaders: [magicHeader; 6] = [
    magicHeader {
        header: &[0x1f, 0x8b, 8],
        f: format::formatGzip,
    },
    magicHeader {
        // Zstd default header.
        header: &[0x28, 0xb5, 0x2f, 0xfd],
        f: format::formatZstd,
    },
    magicHeader {
        // Zstd skippable frame header.
        header: &[0x2a, 0x4d, 0x18],
        f: format::formatZstd,
    },
    magicHeader {
        // LZ4
        header: &[0x4, 0x22, 0x4d, 0x18],
        f: format::formatLZ4,
    },
    magicHeader {
        // Snappy/S2 stream
        header: &[0xff, 0x06, 0x00, 0x00],
        f: format::formatS2,
    },
    magicHeader {
        header: &[0x42, 0x5a, b'h'],
        f: format::formatBZ2,
    },
];

#[derive(Debug, Clone, Default)]
pub struct untarOptions {
    pub ignoreDirs: bool,
    pub ignoreErrs: bool,
    pub prefixAll: String,
}

// disconnectReader will ensure that no reads can take place on
// the upstream reader after close has been called.
pub struct disconnectReader {
    pub r: Arc<parking_lot::Mutex<Option<Box<dyn Read + Send>>>>, // r + mu
}

impl disconnectReader {
    pub fn new(r: Box<dyn Read + Send>) -> disconnectReader {
        disconnectReader { r: Arc::new(parking_lot::Mutex::new(Some(r))) }
    }

    pub fn Read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        let mut d = self.r.lock();
        if let Some(r) = d.as_mut() {
            return r.read(p);
        }
        Err(std::io::Error::new(std::io::ErrorKind::Other, "reader closed"))
    }

    pub fn Close(&self) -> Result<()> {
        let mut d = self.r.lock();
        *d = None;
        Ok(())
    }
}

impl Read for disconnectReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.Read(buf)
    }
}

// Header of one tar entry, as far as the upload callback needs it.
#[derive(Debug, Clone, Default)]
pub struct untarHeader {
    pub Name: String,
    pub Size: i64,
    pub ModTime: Timestamp,
    pub IsDir: bool,
    pub PAXRecords: HashMap<String, String>,
}

// Body of one entry: small entries are read ahead, larger ones are streamed in chunks.
enum entryBody {
    Small(Vec<u8>),
    Stream(chunkReader),
}

struct tarItem {
    hdr: untarHeader,
    body: entryBody,
}

type tarMsg = std::io::Result<tarItem>;

const tarChunk: usize = 128 * 1024;
const tarChunksInFlight: usize = 4;

// chunkReader is the read half of the channel that carries one large entry from the tar thread.
struct chunkReader {
    rx: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    cur: std::io::Cursor<Vec<u8>>,
}

impl Read for chunkReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let n = self.cur.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            match self.rx.recv() {
                Ok(chunk) => self.cur = std::io::Cursor::new(chunk?),
                Err(_) => return Ok(0),
            }
        }
    }
}

fn tarWanted(t: tar::EntryType) -> bool {
    t.is_file() || t.is_dir() || t.is_character_special() || t.is_block_special() || t.is_fifo() || t.is_gnu_sparse()
}

// parsePaxTime parses a PAX time record "<seconds>[.<fraction>]".
fn parsePaxTime(s: &str) -> Option<Timestamp> {
    let (sec, frac) = s.split_once('.').unwrap_or((s, ""));
    let digits: String = frac.chars().chain(std::iter::repeat('0')).take(9).collect();
    Timestamp::from_unix(sec.parse().ok()?, digits.parse().ok()?)
}

fn tarHeaderOf(e: &mut tar::Entry<'_, Box<dyn Read + Send>>) -> std::io::Result<untarHeader> {
    let mut pax = HashMap::new();
    if let Some(exts) = e.pax_extensions()? {
        for x in exts.flatten() {
            pax.insert(String::from_utf8_lossy(x.key_bytes()).into_owned(), String::from_utf8_lossy(x.value_bytes()).into_owned());
        }
    }
    let secs = e.header().mtime().unwrap_or(0) as i64;
    let mtime = pax.get("mtime").and_then(|v| parsePaxTime(v)).or_else(|| Timestamp::from_unix(secs, 0));
    Ok(untarHeader {
        Name: String::from_utf8_lossy(&e.path_bytes()).into_owned(),
        Size: e.size() as i64,
        ModTime: mtime.unwrap_or_default(),
        IsDir: e.header().entry_type().is_dir(),
        PAXRecords: pax,
    })
}

// pumpEntry forwards the rest of one entry; it stops quietly once the consumer dropped its end.
fn pumpEntry(e: &mut impl Read, tx: &std::sync::mpsc::SyncSender<std::io::Result<Vec<u8>>>) {
    loop {
        let mut chunk = vec![0u8; tarChunk];
        let msg = match e.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => {
                chunk.truncate(n);
                Ok(chunk)
            }
            Err(err) => Err(err),
        };
        let failed = msg.is_err();
        if tx.send(msg).is_err() || failed {
            return;
        }
    }
}

// sendEntry hands one entry to the async side; false means the consumer is gone.
fn sendEntry(e: &mut tar::Entry<'_, Box<dyn Read + Send>>, tx: &tokio::sync::mpsc::Sender<tarMsg>) -> std::io::Result<bool> {
    let hdr = tarHeaderOf(e)?;
    if hdr.Size as usize <= xioutil::MediumBlock {
        let mut b = vec![0u8; hdr.Size as usize];
        e.read_exact(&mut b)?;
        return Ok(tx.blocking_send(Ok(tarItem { hdr, body: entryBody::Small(b) })).is_ok());
    }
    let (ctx, crx) = std::sync::mpsc::sync_channel(tarChunksInFlight);
    let body = entryBody::Stream(chunkReader { rx: crx, cur: std::io::Cursor::new(Vec::new()) });
    if tx.blocking_send(Ok(tarItem { hdr, body })).is_err() {
        return Ok(false);
    }
    pumpEntry(e, &ctx);
    Ok(true)
}

fn produceEntries(r: Box<dyn Read + Send>, tx: &tokio::sync::mpsc::Sender<tarMsg>) -> std::io::Result<()> {
    let mut archive = tar::Archive::new(r);
    for entry in archive.entries()? {
        let mut entry = entry?;
        if tarWanted(entry.header().entry_type()) && !sendEntry(&mut entry, tx)? {
            return Ok(());
        }
    }
    Ok(())
}

// tarThread reads the archive on a blocking thread; the channel closing is the end of the archive.
fn tarThread(r: Box<dyn Read + Send>, tx: tokio::sync::mpsc::Sender<tarMsg>) {
    if let Err(e) = produceEntries(r, &tx) {
        let _ = tx.blocking_send(Err(e));
    }
}

// func(reader io.Reader, header tar.Header, name string) error
pub type untarPutObjectFn = Arc<dyn Fn(Box<dyn Read + Send>, untarHeader, String) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;

// decompress wraps the stream into the decoder of the announced compression format.
fn decompress(f: format, bf: impl Read + Send + 'static) -> Result<Box<dyn Read + Send>> {
    Ok(match f {
        format::formatGzip => Box::new(flate2::read::MultiGzDecoder::new(bf)),
        format::formatS2 => Box::new(s2::NewReaderSync(bf)),
        format::formatZstd => {
            // Limit to 16 MiB per stream.
            let mut dec = zstd::stream::read::Decoder::new(bf)?;
            dec.window_log_max(24)?;
            Box::new(dec)
        }
        format::formatBZ2 => Box::new(bzip2::read::MultiBzDecoder::new(bf)),
        format::formatLZ4 => Box::new(lz4_flex::frame::FrameDecoder::new(bf)),
        format::formatUnknown => Box::new(bf),
    })
}

// untarName maps an entry to the object name (None: the entry is skipped).
fn untarName(h: &untarHeader, o: &untarOptions) -> Option<String> {
    let cleaned = pathx::clean(&h.Name);
    if cleaned == "." || cleaned == slashSeparator {
        return None;
    }
    let mut name = if h.IsDir {
        if o.ignoreDirs {
            return None;
        }
        trimLeadingSlash(&pathJoin(&[&h.Name, slashSeparator]))
    } else {
        trimLeadingSlash(&cleaned)
    };
    if !o.prefixAll.is_empty() {
        name = pathJoin(&[&o.prefixAll, &name]);
    }
    Some(name)
}

// noteAsyncErr logs the failure of a small upload, or keeps the first one to fail the whole call.
fn noteAsyncErr(ctx: &Ctx, slot: &parking_lot::Mutex<Option<Error>>, ignoreErrs: bool, err: Error) {
    if ignoreErrs {
        s3LogIf(ctx, Some(&err), &[]);
    } else {
        slot.lock().get_or_insert(err);
    }
}

// untarRun is the state of one untar call: the bounded set of async small uploads and their first error.
struct untarRun {
    ctx: Ctx,
    putObject: untarPutObjectFn,
    o: untarOptions,
    asyncWriters: Arc<tokio::sync::Semaphore>,
    wg: tokio::task::JoinSet<()>,
    asyncErr: Arc<parking_lot::Mutex<Option<Error>>>,
    n: usize,
}

impl untarRun {
    fn firstErr(&self) -> Option<Error> {
        self.asyncErr.lock().take()
    }

    async fn join(&mut self) {
        while self.wg.join_next().await.is_some() {}
    }

    // small entries upload concurrently, their bytes are already in memory.
    async fn putSmall(&mut self, hdr: untarHeader, name: String, data: Vec<u8>) {
        let permit = self.asyncWriters.clone().acquire_owned().await.unwrap();
        let (putObject, asyncErr, ctx, ignoreErrs) = (self.putObject.clone(), self.asyncErr.clone(), self.ctx.clone(), self.o.ignoreErrs);
        self.wg.spawn(async move {
            let rc = disconnectReader::new(Box::new(std::io::Cursor::new(data)));
            let rc_handle = rc.r.clone();
            let res = putObject(Box::new(rc), hdr, name).await;
            *rc_handle.lock() = None;
            drop(permit);
            if let Err(err) = res {
                noteAsyncErr(&ctx, &asyncErr, ignoreErrs, err);
            }
        });
    }

    // large entries upload synchronously while the tar thread streams them.
    async fn putLarge(&mut self, mut hdr: untarHeader, name: String, body: chunkReader) -> Result<()> {
        // If zero or earlier modtime, set to current. Otherwise the resulting objects will be invalid.
        if hdr.ModTime.timestamp_nanos_opt().unwrap_or(0) <= 0 {
            hdr.ModTime = Timestamp::now();
        }
        let rc = disconnectReader::new(Box::new(body));
        let rc_handle = rc.r.clone();
        let res = (self.putObject)(Box::new(rc), hdr, name).await;
        *rc_handle.lock() = None;
        match res {
            Err(err) if self.o.ignoreErrs => {
                s3LogIf(&self.ctx, Some(&err), &[]);
                Ok(())
            }
            other => other,
        }
    }

    async fn handle(&mut self, item: tarItem) -> Result<()> {
        let tarItem { hdr, body } = item;
        let Some(name) = untarName(&hdr, &self.o) else { return Ok(()) };
        self.n += 1;
        match body {
            entryBody::Small(data) => self.putSmall(hdr, name, data).await,
            entryBody::Stream(body) => return self.putLarge(hdr, name, body).await,
        }
        Ok(())
    }

    fn streamErr(&self, err: std::io::Error) -> Error {
        let extra = if self.n > 0 { format!(" after {} successful object(s)", self.n) } else { String::new() };
        anyhow!("tar file error: {}{}", err, extra)
    }
}

pub async fn untar(ctx: &Ctx, r: Box<dyn Read + Send>, putObject: untarPutObjectFn, o: untarOptions) -> Result<()> {
    let (f, bf) = peekMagic(r)?;
    let (tx, mut rx) = tokio::sync::mpsc::channel::<tarMsg>(1);
    let reader = decompress(f, bf)?;
    tokio::task::spawn_blocking(move || tarThread(reader, tx));
    let mut run = untarRun {
        ctx: ctx.clone(),
        putObject,
        o,
        asyncWriters: Arc::new(tokio::sync::Semaphore::new(16)),
        wg: tokio::task::JoinSet::new(),
        asyncErr: Arc::new(parking_lot::Mutex::new(None)),
        n: 0,
    };
    let res = untarLoop(&mut run, &mut rx).await;
    drop(rx);
    run.join().await;
    res?;
    run.firstErr().map_or(Ok(()), Err)
}

async fn untarLoop(run: &mut untarRun, rx: &mut tokio::sync::mpsc::Receiver<tarMsg>) -> Result<()> {
    loop {
        if !run.o.ignoreErrs {
            if let Some(err) = run.firstErr() {
                return Err(err);
            }
        }
        match rx.recv().await {
            None => return Ok(()),
            Some(Err(err)) => return Err(run.streamErr(err)),
            Some(Ok(item)) => run.handle(item).await?,
        }
    }
}
