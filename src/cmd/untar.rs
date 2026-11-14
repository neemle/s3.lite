//! PORT OF go-src/cmd/untar.go (278 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::io::Read;
use std::sync::LazyLock;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of MinIO Object Storage stack
// (GNU AGPLv3, see original source header)

// "archive/tar", "bufio", "bytes", "context", "errors", "fmt", "io", "io/fs", "os", "path",
// "runtime", "sync", "time"
// "github.com/cosnicolaou/pbzip2"
// "github.com/klauspost/compress/s2"
// "github.com/klauspost/compress/zstd"
// gzip "github.com/klauspost/pgzip"
// xioutil "github.com/minio/minio/internal/ioutil"
// "github.com/pierrec/lz4/v4"
use crate::internal::ioutil as xioutil;
use crate::vendor::bufio;
use crate::vendor::errors;
use crate::vendor::io;
use crate::vendor::os;
use crate::vendor::path;
use crate::vendor::pbzip2;
use crate::vendor::s2;
use crate::vendor::tar;
use tokio_util::sync::CancellationToken;
use crate::vendor::context::Context;

// GOMAXPROCS(0)
fn runtime_GOMAXPROCS() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

// Max bzip2 concurrency across calls. 50% of GOMAXPROCS.
pub static bz2Limiter: LazyLock<pbzip2::ConcurrencyPool> = LazyLock::new(|| pbzip2::CreateConcurrencyPool((runtime_GOMAXPROCS() + 1) / 2));

pub fn detect(r: &mut bufio::Reader) -> format {
    let z = match r.Peek(4) {
        Ok(z) => z,
        Err(err) => return format::formatUnknown,
    };
    for f in magicHeaders.iter() {
        if f.header == &z[..f.header.len()] {
            return f.f;
        }
    }
    format::formatUnknown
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

// shares the tar reader between the loop and the (sync) putObject reader
// tarHeaderFileInfo converts tar's headerFileInfo (fs.FileInfo of a tar header) into os::FileInfo.
fn tarHeaderFileInfo(h: tar::headerFileInfo) -> os::FileInfo {
    os::FileInfo::new(&h.Name(), h.Size(), os::FileMode(h.Mode()), h.ModTime(), h.IsDir())
}

struct tarBody(Arc<parking_lot::Mutex<tar::Reader>>);

impl Read for tarBody {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buf)
    }
}

// func(reader io.Reader, info os.FileInfo, name string) error
pub type untarPutObjectFn = Arc<dyn Fn(Box<dyn Read + Send>, os::FileInfo, String) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;

pub async fn untar(ctx: &Context, r: Box<dyn Read + Send>, putObject: untarPutObjectFn, o: untarOptions) -> Result<()> {
    let mut bf = bufio::NewReader(r);
    let f = detect(&mut bf);
    let mut ctx = ctx.clone();
    let mut _cancel_guard = None;
    let r: Box<dyn Read + Send> = match f {
        format::formatGzip => {
            let gz = flate2::read::MultiGzDecoder::new(bf);
            // defer gz.Close()
            Box::new(gz)
        }
        format::formatS2 => Box::new(s2::NewReaderSync(bf)),
        format::formatZstd => {
            // Limit to 16 MiB per stream.
            // TODO(port): zstd.WithDecoderMaxWindow(16<<20)
            let mut dec = zstd::stream::read::Decoder::new(bf)?;
            dec.window_log_max(24)?;
            // defer dec.Close()
            Box::new(dec)
        }
        format::formatBZ2 => {
            let c = ctx.child_token();
            _cancel_guard = Some(c.clone().drop_guard()); // defer cancel()
            ctx = Context::from(c.clone());
            Box::new(pbzip2::NewReader(
                c,
                bf,
                pbzip2::DecompressionOptions(vec![
                    pbzip2::BZConcurrency(((runtime_GOMAXPROCS() + 1) / 2) as i32),
                    pbzip2::BZConcurrencyPool(bz2Limiter.clone()),
                ]),
            ))
        }
        format::formatLZ4 => Box::new(lz4_flex::frame::FrameDecoder::new(bf)),
        format::formatUnknown => Box::new(bf),
        _ => {
            return Err(anyhow!("Unsupported format {}", f));
        }
    };
    let tarReader = Arc::new(parking_lot::Mutex::new(tar::NewReader(r)));
    let mut n = 0;
    let asyncWriters = Arc::new(tokio::sync::Semaphore::new(16));
    let mut wg: tokio::task::JoinSet<()> = tokio::task::JoinSet::new();

    let asyncErr: Arc<parking_lot::Mutex<Option<Error>>> = Arc::new(parking_lot::Mutex::new(None));
    loop {
        if !o.ignoreErrs {
            let err = asyncErr.lock().take();
            if let Some(err) = err {
                return Err(err);
            }
        }

        let next = tarReader.lock().Next();
        let mut header = match next {
            // if no more files are found return
            Err(err) if errors::Is(&err, &*io::EOF) => {
                while let Some(_) = wg.join_next().await {}
                return match asyncErr.lock().take() {
                    Some(e) => Err(e),
                    None => Ok(()),
                };
            }

            // return any other error
            Err(err) => {
                while let Some(_) = wg.join_next().await {}
                let mut extra = String::new();
                if n > 0 {
                    extra = format!(" after {} successful object(s)", n);
                }
                return Err(anyhow!("tar file error: {}{}", err, extra));
            }

            // if the header is nil, just skip it (not sure how this happens)
            Ok(None) => continue,
            Ok(Some(h)) => h,
        };

        let mut name = header.Name.clone();
        let cleaned = path::Clean(&name);
        if cleaned == "." || cleaned == slashSeparator {
            continue;
        }

        match header.Typeflag {
            tar::TypeDir => {
                // = directory
                if o.ignoreDirs {
                    continue;
                }
                name = trimLeadingSlash(&pathJoin(&[&name, slashSeparator]));
            }
            tar::TypeReg | tar::TypeChar | tar::TypeBlock | tar::TypeFifo | tar::TypeGNUSparse => {
                // = regular
                name = trimLeadingSlash(&path::Clean(&name));
            }
            _ => {
                // ignore symlink'ed
                continue;
            }
        }
        if o.prefixAll != "" {
            name = pathJoin(&[&o.prefixAll, &name]);
        }

        // Do small files async
        n += 1;
        if header.Size <= xioutil::MediumBlock as i64 {
            let permit = asyncWriters.clone().acquire_owned().await.unwrap(); // asyncWriters <- struct{}{}
            let mut bufp = xioutil::ODirectPoolMedium.Get();
            let sz = header.Size as usize;
            if let Err(err) = tarReader.lock().read_exact(&mut bufp[..sz]) {
                return Err(err.into());
            }
            let fi = tarHeaderFileInfo(header.FileInfo());
            let putObject = putObject.clone();
            let asyncErr = asyncErr.clone();
            let ignoreErrs = o.ignoreErrs;
            let ctx = ctx.clone();
            let name = name.clone();
            // wg.Add(1)
            wg.spawn(async move {
                let b = bufp[..sz].to_vec();
                let rc = disconnectReader::new(Box::new(std::io::Cursor::new(b)));
                let rc_handle = rc.r.clone();
                let res = putObject(Box::new(rc), fi, name).await;
                if let Err(err) = res {
                    if ignoreErrs {
                        s3LogIf(&ctx, Some(&err), &[]);
                    } else {
                        let mut ae = asyncErr.lock();
                        if ae.is_none() {
                            *ae = Some(err);
                        }
                    }
                }
                // defer: rc.Close(); <-asyncWriters; wg.Done(); xioutil.ODirectPoolMedium.Put(bufp)
                *rc_handle.lock() = None;
                drop(permit);
                xioutil::ODirectPoolMedium.Put(bufp);
            });
            continue;
        }

        // If zero or earlier modtime, set to current.
        // Otherwise the resulting objects will be invalid.
        if header.ModTime.timestamp_nanos_opt().unwrap_or(0) <= 0 {
            header.ModTime = crate::domain::kernel::gotime::Now();
        }

        // Sync upload.
        let rc = disconnectReader::new(Box::new(tarBody(tarReader.clone())));
        let rc_handle = rc.r.clone();
        if let Err(err) = putObject(Box::new(rc), tarHeaderFileInfo(header.FileInfo()), name).await {
            *rc_handle.lock() = None; // rc.Close()
            if o.ignoreErrs {
                s3LogIf(&ctx, Some(&err), &[]);
                continue;
            }
            return Err(err);
        }
        *rc_handle.lock() = None; // rc.Close()
    }
}
