//! PORT OF go-src/cmd/mrf.go (290 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::madmin;
use crate::pkg::wildcard;
use chrono::{DateTime, Utc};
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use std::sync::LazyLock;

pub const mrfOpsQueueSize: usize = 100000;

pub const healDir: &str = ".heal";
pub static healMRFDir: LazyLock<String> =
    LazyLock::new(|| format!("{}{}{}{}{}", bucketMetaPrefix, SlashSeparator, healDir, SlashSeparator, "mrf"));
pub const healMRFMetaFormat: u16 = 1;
pub const healMRFMetaVersionV1: u16 = 1;

/// PartialOperation is a successful upload/delete of an object
/// but not written in all disks (having quorum)
// msgp codegen (mrf_gen.go) replaced by serde derive.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PartialOperation {
    pub Bucket: String,
    pub Object: String,
    pub VersionID: String,
    // TODO(port): msgp `bin` encoding of []byte (needs serde_bytes)
    pub Versions: Vec<u8>,
    pub SetIndex: isize,
    pub PoolIndex: isize,
    pub Queued: crate::domain::kernel::gotime::Time,
    pub BitrotScan: bool,
}

/// mrfState sncapsulates all the information
/// related to the global background MRF.
pub struct mrfState {
    pub opCh: tokio::sync::mpsc::Sender<PartialOperation>,
    // receiving half of opCh (Go channels are shared; Rust splits them)
    pub opChRx: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<PartialOperation>>,

    pub closed: AtomicI32,
    pub closing: AtomicI32,
    // sync.WaitGroup: outstanding addPartialOp calls
    pub wg: AtomicI64,
    // Cancelled by shutdown(): wakes healRoutine, which would otherwise hold opChRx while waiting for the next
    // item (Go: close(opCh) wakes the receiver) and block shutdown's own access to the queue.
    pub quit: tokio_util::sync::CancellationToken,
}

pub fn newMRFState() -> mrfState {
    let (tx, rx) = tokio::sync::mpsc::channel(mrfOpsQueueSize);
    mrfState {
        opCh: tx,
        opChRx: tokio::sync::Mutex::new(rx),
        closed: AtomicI32::new(0),
        closing: AtomicI32::new(0),
        wg: AtomicI64::new(0),
        quit: tokio_util::sync::CancellationToken::new(),
    }
}

/// mrfPartialOpHook, when set, receives each partial operation in place of
/// the queue, so that a test observes what is queued without racing the heal
/// routines that consume it. Production never sets it.
pub static mrfPartialOpHook: arc_swap::ArcSwapOption<Box<dyn Fn(PartialOperation) + Send + Sync>> =
    arc_swap::ArcSwapOption::const_empty();

impl mrfState {
    /// Add a partial S3 operation (put/delete) when one or more disks are offline.
    // TODO(port): Go handles a nil *mrfState receiver (`if m == nil`); callers should pass Option<&mrfState>.
    pub fn addPartialOp(&self, op: PartialOperation) {
        let f = mrfPartialOpHook.load_full();
        if let Some(f) = f {
            (*f)(op);
            return;
        }

        if self.closed.load(Ordering::SeqCst) == 1 {
            return;
        }

        self.wg.fetch_add(1, Ordering::SeqCst);
        scopeguard::defer! { self.wg.fetch_sub(1, Ordering::SeqCst); }

        if self.closing.load(Ordering::SeqCst) == 1 {
            return;
        }

        match self.opCh.try_send(op) {
            Ok(()) => {}
            Err(_) => {}
        }
    }

    /// Do not accept new MRF operations anymore and start to save
    /// the current heal status in one available disk
    pub async fn shutdown(&self) {
        self.closing.store(1, Ordering::SeqCst);
        // m.wg.Wait()
        while self.wg.load(Ordering::SeqCst) > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        // close(m.opCh)
        self.quit.cancel();
        self.opChRx.lock().await.close();
        self.closed.store(1, Ordering::SeqCst);

        if self.opChRx.lock().await.len() > 0 {
            healingLogEvent(&crate::vendor::context::Background(), &format!("Saving MRF healing data ({} entries)", self.opChRx.lock().await.len()), &[]);
        }

        // newReader: Go streams through an io.Pipe fed by a goroutine; here the whole
        // stream is serialised into memory and handed over as a reader.
        let newReader = || async {
            let mut buf: Vec<u8> = Vec::new();
            // Initialize MRF meta header.
            let mut data = [0u8; 4];
            data[0..2].copy_from_slice(&healMRFMetaFormat.to_le_bytes());
            data[2..4].copy_from_slice(&healMRFMetaVersionV1.to_le_bytes());
            buf.extend_from_slice(&data);
            let mut rx = self.opChRx.lock().await;
            while let Ok(item) = rx.try_recv() {
                match item.MarshalMsg(std::mem::take(&mut buf)) {
                    Ok(b) => buf = b,
                    Err(_) => break,
                }
            }
            std::io::Cursor::new(buf)
        };

        let localDrives = {
            let _g = globalLocalDrivesMu.read();
            cloneDrives(&globalLocalDrivesMap)
        };

        for localDrive in localDrives {
            let localDrive = match localDrive {
                None => continue,
                Some(d) => d,
            };
            let mut r = newReader().await;
            let err = localDrive
                .CreateFile(&crate::vendor::context::Background(), "".to_string(), StoragePath::new(minioMetaBucket.to_string(), pathJoin(&[&healMRFDir, "list.bin"]).to_string()), FileSource { size: -1, reader: &mut r })
                .await;
            if err.is_ok() {
                break;
            }
        }
    }

    pub async fn startMRFPersistence(&self) {
        let loadMRF = |mut rc: Box<dyn std::io::Read + Send>, opCh: tokio::sync::mpsc::Sender<PartialOperation>| async move {
            let mut data = [0u8; 4];
            let n = rc.read(&mut data)?;
            if n != data.len() {
                return Err(anyhow!("heal mrf: no data"));
            }
            // Read resync meta header
            match u16::from_le_bytes([data[0], data[1]]) {
                healMRFMetaFormat => {}
                v => return Err(anyhow!("heal mrf: unknown format: {}", v)),
            }
            match u16::from_le_bytes([data[2], data[3]]) {
                healMRFMetaVersionV1 => {}
                v => return Err(anyhow!("heal mrf: unknown version: {}", v)),
            }

            let mut rest = Vec::new();
            rc.read_to_end(&mut rest)?;
            let mut bts: &[u8] = &rest;
            while !bts.is_empty() {
                let mut op = PartialOperation::default();
                match op.UnmarshalMsg(bts) {
                    Ok(r) => bts = r,
                    Err(_) => break,
                }
                let _ = opCh.send(op).await;
            }

            Ok::<(), Error>(())
        };

        let localDrives = {
            let _g = globalLocalDrivesMu.read();
            cloneDrives(&globalLocalDrivesMap)
        };

        for localDrive in localDrives {
            let localDrive = match localDrive {
                None => continue,
                Some(d) => d,
            };
            let rc = match localDrive.ReadFileStream(&crate::vendor::context::Background(), StoragePath::new(minioMetaBucket.to_string(), (pathJoin(&[&healMRFDir, "list.bin"])).to_string()), 0, -1).await {
                Err(_) => continue,
                Ok(rc) => rc,
            };
            let mut rc = rc;
            let mut rcBytes: Vec<u8> = Vec::new();
            if tokio::io::AsyncReadExt::read_to_end(&mut rc, &mut rcBytes).await.is_err() {
                continue;
            }
            if let Err(_) = loadMRF(Box::new(std::io::Cursor::new(rcBytes)), self.opCh.clone()).await {
                continue;
            }
            // finally delete the file after processing mrf entries
            let _ = localDrive.Delete(&GlobalContext, minioMetaBucket.to_string(), (pathJoin(&[&healMRFDir, "list.bin"])).to_string(), DeleteOptions::default()).await;
            break;
        }
    }
}

pub static healSleeper: LazyLock<Arc<dynamicSleeper>> = LazyLock::new(|| newDynamicSleeper(5.0, Duration::from_secs(1), false));

impl mrfState {
    /// healRoutine listens to new disks reconnection events and
    /// issues healing requests for queued objects belonging to the
    /// corresponding erasure set
    pub async fn healRoutine(&self, z: &erasureServerPools) {
        loop {
            let u = tokio::select! {
                _ = GlobalContext.Done() => {
                    return;
                }
                _ = self.quit.cancelled() => {
                    return;
                }
                u = async { self.opChRx.lock().await.recv().await } => {
                    match u {
                        None => return,
                        Some(u) => u,
                    }
                }
            };

            // We might land at .metacache, .trash, .multipart
            // no need to heal them skip, only when bucket
            // is '.minio.sys'
            if u.Bucket == minioMetaBucket {
                // No MRF needed for temporary objects
                if wildcard::Match("buckets/*/.metacache/*", &u.Object) {
                    continue;
                }
                if wildcard::Match("tmp/*", &u.Object) {
                    continue;
                }
                if wildcard::Match("multipart/*", &u.Object) {
                    continue;
                }
                if wildcard::Match("tmp-old/*", &u.Object) {
                    continue;
                }
            }

            let now = crate::domain::kernel::gotime::Now();
            if (now - u.Queued).to_std().unwrap_or_default() < Duration::from_secs(1) {
                // let recently failed networks to reconnect
                // making MRF wait for 1s before retrying,
                // i.e 4 reconnect attempts.
                tokio::time::sleep(Duration::from_secs(1)).await;
            }

            // wait on timer per heal
            let wait = healSleeper.Timer(&crate::vendor::context::Background());

            let mut scan = madmin::HealNormalScan;
            if u.BitrotScan {
                scan = madmin::HealDeepScan;
            }

            if u.Object == "" {
                let _ = healBucket(&u.Bucket, scan).await; // Go ignores the returned error
            } else {
                if u.Versions.len() > 0 {
                    let vers = u.Versions.len() / 16;
                    if vers > 0 {
                        for i in 0..vers {
                            let _ = healObject(&u.Bucket, &u.Object, &uuid::Uuid::from_slice(&u.Versions[16 * i..16 * i + 16]).unwrap().to_string(), scan).await; // Go ignores the returned error
                        }
                    }
                } else {
                    let _ = healObject(&u.Bucket, &u.Object, &u.VersionID, scan).await; // Go ignores the returned error
                }
            }

            wait.await;
        }
    }
}
