//! PORT OF go-src/cmd/mrf.go (290 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;

use crate::admin_types;
use crate::pkg::wildcard;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use std::sync::LazyLock;

pub(crate) const MRF_OPS_QUEUE_SIZE: usize = 100000;

pub(crate) const HEAL_DIR: &str = ".heal";
pub(crate) static HEAL_MRF_DIR: LazyLock<String> =
    LazyLock::new(|| format!("{}{}{}{}{}", BUCKET_META_PREFIX, SLASH_SEPARATOR, HEAL_DIR, SLASH_SEPARATOR, "mrf"));
pub const HEAL_MRF_META_FORMAT: u16 = 1;
pub(crate) const HEAL_MRF_META_VERSION_V1: u16 = 1;

/// PartialOperation is a successful upload/delete of an object
/// but not written in all disks (having quorum)
// msgp codegen (mrf_gen.go) replaced by serde derive.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PartialOperation {
    #[serde(rename = "Bucket")]
    pub bucket: String,
    #[serde(rename = "Object")]
    pub object: String,
    #[serde(rename = "VersionID")]
    pub version_id: String,
    // TODO(port): msgp `bin` encoding of []byte (needs serde_bytes)
    #[serde(rename = "Versions")]
    pub versions: Vec<u8>,
    #[serde(rename = "SetIndex")]
    pub set_index: isize,
    #[serde(rename = "PoolIndex")]
    pub pool_index: isize,
    #[serde(rename = "Queued")]
    pub queued: Timestamp,
    #[serde(rename = "BitrotScan")]
    pub bitrot_scan: bool,
}

/// mrfState sncapsulates all the information
/// related to the global background MRF.
pub struct MrfState {
    pub op_ch: tokio::sync::mpsc::Sender<PartialOperation>,
    // receiving half of opCh (Go channels are shared; Rust splits them)
    pub op_ch_rx: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<PartialOperation>>,

    pub closed: AtomicI32,
    pub closing: AtomicI32,
    // sync.WaitGroup: outstanding addPartialOp calls
    pub wg: AtomicI64,
    // Cancelled by shutdown(): wakes healRoutine, which would otherwise hold opChRx while waiting for the next
    // item (Go: close(opCh) wakes the receiver) and block shutdown's own access to the queue.
    pub quit: tokio_util::sync::CancellationToken,
}

pub(crate) fn new_mrf_state() -> MrfState {
    let (sender, receiver) = tokio::sync::mpsc::channel(MRF_OPS_QUEUE_SIZE);
    MrfState {
        op_ch: sender,
        op_ch_rx: tokio::sync::Mutex::new(receiver),
        closed: AtomicI32::new(0),
        closing: AtomicI32::new(0),
        wg: AtomicI64::new(0),
        quit: tokio_util::sync::CancellationToken::new(),
    }
}


impl HealState {
    /// Queue a partial operation for the MRF healer: the test hook, when set, receives it in place of the queue.
    pub fn add_partial_op(&self, op: PartialOperation) {
        if let Some(f) = self.mrf_partial_op_hook.load_full() {
            (*f)(op);
            return;
        }
        self.mrf_state.add_partial_op(op);
    }
}

impl MrfState {
    /// Add a partial S3 operation (put/delete) when one or more disks are offline.
    // TODO(port): Go handles a nil *mrfState receiver (`if m == nil`); callers should pass Option<&mrfState>.
    pub fn add_partial_op(&self, op: PartialOperation) {
        if self.closed.load(Ordering::SeqCst) == 1 {
            return;
        }

        self.wg.fetch_add(1, Ordering::SeqCst);
        scopeguard::defer! { self.wg.fetch_sub(1, Ordering::SeqCst); }

        if self.closing.load(Ordering::SeqCst) == 1 {
            return;
        }

        if let Ok(()) = self.op_ch.try_send(op) {}
    }

    /// Do not accept new MRF operations anymore and start to save
    /// the current heal status in one available disk
    pub async fn shutdown(&self, drives: &LocalDrives, sys_dirs: &SysDirs) {
        self.closing.store(1, Ordering::SeqCst);
        // m.wg.Wait()
        while self.wg.load(Ordering::SeqCst) > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        // close(m.opCh)
        self.quit.cancel();
        self.op_ch_rx.lock().await.close();
        self.closed.store(1, Ordering::SeqCst);

        if !self.op_ch_rx.lock().await.is_empty() {
            healing_log_event(&Ctx::background(), &format!("Saving MRF healing data ({} entries)", self.op_ch_rx.lock().await.len()), &[]);
        }

        // newReader: Go streams through an io.Pipe fed by a goroutine; here the whole
        // stream is serialised into memory and handed over as a reader.
        let new_reader = || async {
            let mut buffer: Vec<u8> = Vec::new();
            // Initialize MRF meta header.
            let mut data = [0u8; 4];
            data[0..2].copy_from_slice(&HEAL_MRF_META_FORMAT.to_le_bytes());
            data[2..4].copy_from_slice(&HEAL_MRF_META_VERSION_V1.to_le_bytes());
            buffer.extend_from_slice(&data);
            let mut receiver = self.op_ch_rx.lock().await;
            while let Ok(item) = receiver.try_recv() {
                match item.marshal_msg(std::mem::take(&mut buffer)) {
                    Ok(b) => buffer = b,
                    Err(_) => break,
                }
            }
            std::io::Cursor::new(buffer)
        };

        let local_drives = drives.snapshot();

        for local_drive in local_drives {
            let Some(local_drive) = local_drive else { continue };
            let mut r = new_reader().await;
            let error = local_drive
                .create_file(&Ctx::background(), "".to_string(), StoragePath::new(sys_dirs.meta().to_string(), path_join(&[&HEAL_MRF_DIR, "list.bin"]).clone()), FileSource { size: -1, reader: &mut r })
                .await;
            if error.is_ok() {
                break;
            }
        }
    }

    pub(crate) async fn start_mrf_persistence(&self, drives: &LocalDrives, sys_dirs: &SysDirs) {
        let load_mrf = |mut rc: Box<dyn std::io::Read + Send>, op_ch: tokio::sync::mpsc::Sender<PartialOperation>| async move {
            let mut data = [0u8; 4];
            let n = rc.read(&mut data)?;
            if n != data.len() {
                return Err(anyhow!("heal mrf: no data"));
            }
            // Read resync meta header
            match u16::from_le_bytes([data[0], data[1]]) {
                HEAL_MRF_META_FORMAT => {}
                v => return Err(anyhow!("heal mrf: unknown format: {v}")),
            }
            match u16::from_le_bytes([data[2], data[3]]) {
                HEAL_MRF_META_VERSION_V1 => {}
                v => return Err(anyhow!("heal mrf: unknown version: {v}")),
            }

            let mut rest = Vec::new();
            rc.read_to_end(&mut rest)?;
            let mut bytes: &[u8] = &rest;
            while !bytes.is_empty() {
                let mut op = PartialOperation::default();
                match op.unmarshal_msg(bytes) {
                    Ok(r) => bytes = r,
                    Err(_) => break,
                }
                let _ = op_ch.send(op).await;
            }

            Ok::<(), Error>(())
        };

        let local_drives = drives.snapshot();

        for local_drive in local_drives {
            let Some(local_drive) = local_drive else { continue };
            let path = StoragePath::new(sys_dirs.meta().to_string(), path_join(&[&HEAL_MRF_DIR, "list.bin"]));
            let Ok(mut rc) = local_drive.read_file_stream(&Ctx::background(), path, 0, -1).await else {
                continue;
            };
            let mut rc_bytes: Vec<u8> = Vec::new();
            if tokio::io::AsyncReadExt::read_to_end(&mut rc, &mut rc_bytes).await.is_err() {
                continue;
            }
            if load_mrf(Box::new(std::io::Cursor::new(rc_bytes)), self.op_ch.clone()).await.is_err() {
                continue;
            }
            // finally delete the file after processing mrf entries
            let _ = local_drive.delete(&GLOBAL_CONTEXT, sys_dirs.meta().to_string(), (path_join(&[&HEAL_MRF_DIR, "list.bin"])).clone(), DeleteOptions::default()).await;
            break;
        }
    }
}

pub(crate) static HEAL_SLEEPER: LazyLock<Arc<DynamicSleeper>> = LazyLock::new(|| new_dynamic_sleeper(5.0, Duration::from_secs(1), false));

impl MrfState {
    /// healRoutine listens to new disks reconnection events and
    /// issues healing requests for queued objects belonging to the
    /// corresponding erasure set
    pub(crate) async fn heal_routine(&self, erasure_server_pools: &ErasureServerPools) {
        let bg_heal = erasure_server_pools.deps.heal.background_heal_state.clone();
        loop {
            let u = tokio::select! {
                _ = GLOBAL_CONTEXT.cancelled() => {
                    return;
                }
                _ = self.quit.cancelled() => {
                    return;
                }
                u = async { self.op_ch_rx.lock().await.recv().await } => {
                    match u {
                        None => return,
                        Some(u) => u,
                    }
                }
            };

            // We might land at .metacache, .trash, .multipart
            // no need to heal them skip, only when bucket
            // is '.minio.sys'
            if u.bucket == erasure_server_pools.sys().meta() {
                // No MRF needed for temporary objects
                if wildcard::match_("buckets/*/.metacache/*", &u.object) {
                    continue;
                }
                if wildcard::match_("tmp/*", &u.object) {
                    continue;
                }
                if wildcard::match_("multipart/*", &u.object) {
                    continue;
                }
                if wildcard::match_("tmp-old/*", &u.object) {
                    continue;
                }
            }

            let now = Timestamp::now();
            if (now - u.queued).to_std().unwrap_or_default() < Duration::from_secs(1) {
                // let recently failed networks to reconnect
                // making MRF wait for 1s before retrying,
                // i.e 4 reconnect attempts.
                tokio::time::sleep(Duration::from_secs(1)).await;
            }

            // wait on timer per heal
            let wait = HEAL_SLEEPER.timer(&Ctx::background());

            let mut scan = admin_types::HEAL_NORMAL_SCAN;
            if u.bitrot_scan {
                scan = admin_types::HEAL_DEEP_SCAN;
            }

            if u.object.is_empty() {
                let _ = heal_bucket(&bg_heal, &u.bucket, scan).await; // Go ignores the returned error
            } else if !u.versions.is_empty() {
                let vers = u.versions.len() / 16;
                if vers > 0 {
                    for i in 0..vers {
                        let _ = perform_heal_object(&bg_heal, &u.bucket, &u.object, &uuid::Uuid::from_slice(&u.versions[16 * i..16 * i + 16]).unwrap().to_string(), scan).await; // Go ignores the returned error
                    }
                }
            } else {
                let _ = perform_heal_object(&bg_heal, &u.bucket, &u.object, &u.version_id, scan).await; // Go ignores the returned error
            }

            wait.await;
        }
    }
}
