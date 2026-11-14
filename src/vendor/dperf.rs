//! vendor shim `dperf` (owner: G4) -- stand-in for github.com/minio/dperf/pkg/dperf.
//! Simplified drive throughput benchmark: sequential write (+fsync) then sequential read of a
//! temporary file in each path. TODO(port): O_DIRECT / aligned buffers like the real dperf.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use tokio_util::sync::CancellationToken;

/// Perf is the per-drive result.
#[derive(Clone, Debug, Default)]
pub struct Perf {
    pub Path: String,
    pub ReadThroughput: u64,
    pub WriteThroughput: u64,
    pub Error: Option<String>,
}

/// DrivePerf options.
#[derive(Clone, Debug, Default)]
pub struct DrivePerf {
    pub Serial: bool,
    pub BlockSize: u64,
    pub FileSize: u64,
}

fn runOne(path: String, blockSize: u64, fileSize: u64) -> Perf {
    use std::io::{Read, Write};
    let mut res = Perf { Path: path.clone(), ..Default::default() };
    let bs = if blockSize == 0 { 4 << 20 } else { blockSize } as usize;
    let fs = if fileSize == 0 { 1 << 30 } else { fileSize };
    let file = std::path::Path::new(&path).join(format!("dperf-{}", uuid::Uuid::new_v4()));
    let r: std::io::Result<()> = (|| {
        let buf = vec![0xa5u8; bs];
        let start = std::time::Instant::now();
        {
            let mut f = std::fs::File::create(&file)?;
            let mut written: u64 = 0;
            while written < fs {
                let n = std::cmp::min(bs as u64, fs - written) as usize;
                f.write_all(&buf[..n])?;
                written += n as u64;
            }
            f.sync_all()?;
        }
        let el = start.elapsed().as_secs_f64().max(1e-9);
        res.WriteThroughput = (fs as f64 / el) as u64;

        let mut rbuf = vec![0u8; bs];
        let start = std::time::Instant::now();
        {
            let mut f = std::fs::File::open(&file)?;
            let mut total: u64 = 0;
            loop {
                let n = f.read(&mut rbuf)?;
                if n == 0 {
                    break;
                }
                total += n as u64;
            }
        }
        let el = start.elapsed().as_secs_f64().max(1e-9);
        res.ReadThroughput = (fs as f64 / el) as u64;
        Ok(())
    })();
    let _ = std::fs::remove_file(&file);
    if let Err(e) = r {
        res.Error = Some(e.to_string());
    }
    res
}

impl DrivePerf {
    /// Run runs the benchmark on all given paths, returning one Perf per path (in order).
    pub async fn Run(&self, ctx: CancellationToken, paths: Vec<String>) -> (Vec<Perf>, Option<Error>) {
        let (bs, fs) = (self.BlockSize, self.FileSize);
        let mut results: Vec<Perf> = Vec::with_capacity(paths.len());
        if self.Serial {
            for p in paths.into_iter() {
                if ctx.is_cancelled() {
                    return (results, Some(anyhow!("context canceled")));
                }
                let r = tokio::task::spawn_blocking(move || runOne(p, bs, fs)).await;
                match r {
                    Ok(r) => results.push(r),
                    Err(e) => return (results, Some(anyhow!("{}", e))),
                }
            }
        } else {
            let mut handles = Vec::with_capacity(paths.len());
            for p in paths.into_iter() {
                handles.push(tokio::task::spawn_blocking(move || runOne(p, bs, fs)));
            }
            for h in handles {
                match h.await {
                    Ok(r) => results.push(r),
                    Err(e) => return (results, Some(anyhow!("{}", e))),
                }
            }
        }
        let err = if ctx.is_cancelled() { Some(anyhow!("context canceled")) } else { None };
        (results, err)
    }
}
