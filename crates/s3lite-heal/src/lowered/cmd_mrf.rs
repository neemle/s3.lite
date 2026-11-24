//! Items lowered out of `cmd/mrf` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::storage::{FileSource, StorageAPI, StoragePath};
use crate::cmd::{
    AllHealState, DynamicSleeper, PartialOperation, heal_bucket, healing_log_event,
    new_dynamic_sleeper, perform_heal_object,
};
use std::sync::{Arc, LazyLock};
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::DeleteOptions;
use std::time::Duration;
use s3lite_ports::cmd::LocalDrives;
use anyhow::{Result, anyhow};
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_kernel::domain::kernel::wildcard;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};

pub const MRF_OPS_QUEUE_SIZE: usize = 100000;

pub(crate) const HEAL_DIR: &str = ".heal";

pub(crate) static HEAL_MRF_DIR: LazyLock<String> =
    LazyLock::new(|| format!("{}{}{}{}{}", BUCKET_META_PREFIX, SLASH_SEPARATOR, HEAL_DIR, SLASH_SEPARATOR, "mrf"));

pub const HEAL_MRF_META_FORMAT: u16 = 1;

pub const HEAL_MRF_META_VERSION_V1: u16 = 1;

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

pub fn new_mrf_state() -> MrfState {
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

/// Where a drive keeps the operations that were queued when the server stopped.
pub fn mrf_list_path(sys_dirs: &SysDirs) -> StoragePath {
    StoragePath::new(sys_dirs.meta().to_string(), path_join(&[&HEAL_MRF_DIR, "list.bin"]))
}

/// The operations a drive persisted at shutdown: a header (format, version), then the operations one after the other.
pub fn parse_mrf_list(data: &[u8]) -> Result<Vec<PartialOperation>> {
    let [format_low, format_high, version_low, version_high, operations_data @ ..] = data else {
        return Err(anyhow!("heal mrf: no data"));
    };
    // Read resync meta header
    match u16::from_le_bytes([*format_low, *format_high]) {
        HEAL_MRF_META_FORMAT => {}
        format => return Err(anyhow!("heal mrf: unknown format: {format}")),
    }
    match u16::from_le_bytes([*version_low, *version_high]) {
        HEAL_MRF_META_VERSION_V1 => {}
        version => return Err(anyhow!("heal mrf: unknown version: {version}")),
    }

    let mut operations = Vec::new();
    let mut remaining = operations_data;
    while !remaining.is_empty() {
        let mut operation = PartialOperation::default();
        match operation.unmarshal_msg(remaining) {
            Ok(rest) => remaining = rest,
            Err(_) => break,
        }
        operations.push(operation);
    }
    Ok(operations)
}

/// Temporary objects of the system bucket (metacache, tmp, multipart) need no healing.
pub fn is_temporary_operation(operation: &PartialOperation, meta_bucket: &str) -> bool {
    operation.bucket == meta_bucket && ["buckets/*/.metacache/*", "tmp/*", "multipart/*", "tmp-old/*"].iter().any(|pattern| wildcard::match_(pattern, &operation.object))
}

/// Heals what a queued operation names: a bucket, or an object (or the listed versions of it).
pub(crate) async fn heal_operation(background_heal: &Arc<AllHealState>, operation: &PartialOperation) {
    let scan = if operation.bitrot_scan { admin_types::HEAL_DEEP_SCAN } else { admin_types::HEAL_NORMAL_SCAN };
    // Go ignores the returned errors
    if operation.object.is_empty() {
        let _ = heal_bucket(background_heal, &operation.bucket, scan).await;
    } else if operation.versions.is_empty() {
        let _ = perform_heal_object(background_heal, &operation.bucket, &operation.object, &operation.version_id, scan).await;
    } else {
        for version in operation.versions.chunks_exact(16) {
            let _ = perform_heal_object(background_heal, &operation.bucket, &operation.object, &uuid::Uuid::from_slice(version).unwrap().to_string(), scan).await;
        }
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

        // a full queue drops the operation, like the select with a default of the original
        let _ = self.op_ch.try_send(op);
    }

    /// The queued operations, serialised as a drive keeps them (Go streams through an io.Pipe fed by a goroutine; here the
    /// whole stream is serialised into memory and handed over as a reader).
    pub async fn serialise_queue(&self) -> std::io::Cursor<Vec<u8>> {
        let mut buffer: Vec<u8> = Vec::new();
        // Initialize MRF meta header.
        buffer.extend_from_slice(&HEAL_MRF_META_FORMAT.to_le_bytes());
        buffer.extend_from_slice(&HEAL_MRF_META_VERSION_V1.to_le_bytes());
        let mut receiver = self.op_ch_rx.lock().await;
        while let Ok(item) = receiver.try_recv() {
            buffer = item.marshal_msg(std::mem::take(&mut buffer)).expect("the encoder of an operation cannot fail");
        }
        std::io::Cursor::new(buffer)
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

        let queued = self.op_ch_rx.lock().await.len();
        if queued > 0 {
            healing_log_event(&Ctx::background(), &format!("Saving MRF healing data ({queued} entries)"), &[]);
        }

        // The queue is emptied once, into the list: a drive that does not take it leaves the list for the next one.
        let mut list: Option<Vec<u8>> = None;
        for local_drive in drives.snapshot().into_iter().flatten() {
            if list.is_none() {
                list = Some(self.serialise_queue().await.into_inner());
            }
            let mut reader = std::io::Cursor::new(list.clone().unwrap_or_default());
            let saved = local_drive.create_file(&Ctx::background(), "".to_string(), mrf_list_path(sys_dirs), FileSource { size: -1, reader: &mut reader }).await;
            if saved.is_ok() {
                break;
            }
        }
    }

    /// Queues the operations a drive persisted at shutdown.
    pub(crate) async fn load_persisted(&self, local_drive: &Arc<dyn StorageAPI>, sys_dirs: &SysDirs) -> Result<()> {
        let mut stream = local_drive.read_file_stream(&Ctx::background(), mrf_list_path(sys_dirs), 0, -1).await?;
        let mut data: Vec<u8> = Vec::new();
        // (a list that cannot be read and one that cannot be parsed are one failure of the load)
        let parsed = tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut data).await.map_err(anyhow::Error::from).and_then(|_| parse_mrf_list(&data));
        for operation in parsed? {
            let _ = self.op_ch.send(operation).await;
        }
        Ok(())
    }

    pub async fn start_mrf_persistence(&self, drives: &LocalDrives, sys_dirs: &SysDirs) {
        for local_drive in drives.snapshot().into_iter().flatten() {
            if self.load_persisted(&local_drive, sys_dirs).await.is_err() {
                continue;
            }
            // finally delete the file after processing mrf entries
            let _ = local_drive.delete(&GLOBAL_CONTEXT, sys_dirs.meta().to_string(), path_join(&[&HEAL_MRF_DIR, "list.bin"]), DeleteOptions::default()).await;
            break;
        }
    }
}

pub(crate) static HEAL_SLEEPER: LazyLock<Arc<DynamicSleeper>> = LazyLock::new(|| new_dynamic_sleeper(5.0, Duration::from_secs(1), false));

impl MrfState {
    /// The next queued operation; none once the server or the queue is shut down.
    pub(crate) async fn next_operation(&self) -> Option<PartialOperation> {
        tokio::select! {
            _ = GLOBAL_CONTEXT.cancelled() => None,
            _ = self.quit.cancelled() => None,
            operation = async { self.op_ch_rx.lock().await.recv().await } => operation,
        }
    }

    /// healRoutine listens to new disks reconnection events and
    /// issues healing requests for queued objects belonging to the
    /// corresponding erasure set
    pub async fn heal_routine(&self, background_heal: Arc<AllHealState>, meta_dir: &str) {
        while let Some(operation) = self.next_operation().await {
            // We might land at .metacache, .trash, .multipart
            // no need to heal them skip, only when bucket
            // is the system bucket
            if is_temporary_operation(&operation, meta_dir) {
                continue;
            }

            if (Timestamp::now() - operation.queued).to_std().unwrap_or_default() < Duration::from_secs(1) {
                // let recently failed networks to reconnect
                // making MRF wait for 1s before retrying,
                // i.e 4 reconnect attempts.
                tokio::time::sleep(Duration::from_secs(1)).await;
            }

            // wait on timer per heal
            let wait = HEAL_SLEEPER.timer(&Ctx::background());
            heal_operation(&background_heal, &operation).await;
            wait.await;
        }
    }
}
