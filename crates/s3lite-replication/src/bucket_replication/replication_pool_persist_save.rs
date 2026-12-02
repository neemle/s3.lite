use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use std::sync::atomic::Ordering;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::bucket_replication::constants::{MRF_RETRY_LIMIT, MRF_SAVE_INTERVAL};
use crate::bucket_replication::resync_replication::{is_valid_marker, queue_replication_heal};
use crate::bucket_replication::replication_pool::ReplicationPool;
use crate::bucket_replication::mrf_event::MrfEvent;

impl ReplicationPool {
    pub async fn persist_mrf(self: Arc<Self>) {
        let mut entries: HashMap<String, MRFReplicateEntry> = HashMap::new();
        let save_timer = tokio::time::sleep(MRF_SAVE_INTERVAL);
        tokio::pin!(save_timer);
        loop {
            let save_rx = self.mrf_save.receiver.clone();
            match self.next_mrf_event(&mut save_timer, &save_rx).await {
                MrfEvent::Tick => {
                    self.save_mrf_to_disk(&mut entries).await;
                    save_timer.set(tokio::time::sleep(MRF_SAVE_INTERVAL));
                }
                // a closed queue ends the routine the way a stop does
                MrfEvent::Canceled | MrfEvent::Received(None) => {
                    let _ = self.mrf_stop.sender.try_send(());
                    save_rx.lock().await.close(); // xioutil.SafeClose(p.mrfSaveCh)
                    // We try to save if possible, but we don't care beyond that.
                    self.save_mrf_to_disk(&mut entries).await;
                    return;
                }
                MrfEvent::Received(Some(received)) => self.collect_mrf(&mut entries, received).await,
            }
        }
    }

    pub(super) async fn next_mrf_event(&self, save_timer: &mut std::pin::Pin<&mut tokio::time::Sleep>, save_rx: &Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<MRFReplicateEntry>>>) -> MrfEvent {
        tokio::select! {
            _ = save_timer => MrfEvent::Tick,
            _ = self.ctx.cancelled() => MrfEvent::Canceled,
            received = async { save_rx.lock().await.recv().await } => MrfEvent::Received(received),
        }
    }

    /// Collects an entry of a failed object, and saves the entries when there are many.
    pub(super) async fn collect_mrf(self: &Arc<Self>, entries: &mut HashMap<String, MRFReplicateEntry>, received: MRFReplicateEntry) {
        entries.insert(received.version_id.clone(), received);
        if entries.len() >= self.mrf_max_entries.load(Ordering::SeqCst) {
            self.save_mrf_to_disk(entries).await;
        }
    }

    /// saveMRFToDisk: saves the collected entries and forgets them.
    pub(super) async fn save_mrf_to_disk(self: &Arc<Self>, entries: &mut HashMap<String, MRFReplicateEntry>) {
        if entries.is_empty() {
            return;
        }

        // queue all entries for healing before overwriting the node mrf file
        if !context_canceled(&self.ctx) {
            self.queue_mrf_heal().await;
        }

        self.save_mrf_entries(&self.ctx, entries).await;

        *entries = HashMap::new();
    }

    pub fn queue_mrf_save(&self, entry: MRFReplicateEntry) {
        self.queue_mrf_save_with_ctx(&GLOBAL_CONTEXT, entry)
    }

    /// queue_mrf_save under the context the failed object was collected under: an entry collected
    /// after that context is gone is dropped, which is what the node-wide context means for the pool.
    pub(super) fn queue_mrf_save_with_ctx(&self, ctx: &Ctx, entry: MRFReplicateEntry) {
        if entry.retry_count > MRF_RETRY_LIMIT {
            // let scanner catch up if retry count exceeded
            self.stats.mrf_stats.total_dropped_count.fetch_add(1, Ordering::SeqCst);
            self.stats.mrf_stats.total_dropped_bytes.fetch_add(entry.sz as u64, Ordering::SeqCst);
            repl_log_once_if(ctx, anyhow!("Replication MRF retry limit reached; further repair is deferred to the scanner"), "replication-mrf-retry-limit", &[logger::WARNING_KIND]);
            return;
        }

        // select { case <-ctx.Done(): return; case <-p.mrfStopCh: return; default: ... }
        if ctx.err().is_some() {
            return;
        }
        if let Ok(mut receiver) = self.mrf_stop.receiver.try_lock()
            && receiver.try_recv().is_ok() {
                return;
            }
        if self.mrf_save.sender.try_send(entry.clone()).is_err() {
            self.stats.mrf_stats.total_dropped_count.fetch_add(1, Ordering::SeqCst);
            self.stats.mrf_stats.total_dropped_bytes.fetch_add(entry.sz as u64, Ordering::SeqCst);
            repl_log_once_if(ctx, anyhow!("Replication MRF queue is full; dropped entries will need scanner repair"), "replication-mrf-queue-full", &[logger::WARNING_KIND]);
        }
    }

    /// The directory of the system metadata and the path in it of the file of the failed objects of this node.
    pub(super) fn mrf_location(&self) -> (String, String) {
        let file = format!("{}.bin", self.app.host_ports().node.local_node_name_hex());
        (self.obj_layer.sys_dirs().meta().to_string(), path_join(&[&REPLICATION_MRF_DIR, &file]))
    }

    pub async fn persist_to_drive(&self, ctx: &Ctx, entries: MRFReplicateEntries) {
        // TODO(port): io.Pipe + msgp.Writer goroutine replaced by an in-memory buffer (4-byte header + msgpack body).
        let new_reader = || -> std::io::Cursor<Vec<u8>> {
            // Initialize MRF meta header.
            let mut data: Vec<u8> = vec![0u8; 4];
            data[0..2].copy_from_slice(&(MRF_META_FORMAT as u16).to_le_bytes());
            data[2..4].copy_from_slice(&(MRF_META_VERSION as u16).to_le_bytes());
            let body = entries.marshal_msg(Vec::new()).unwrap_or_default(); // v.EncodeMsg(mw)
            data.extend_from_slice(&body);
            std::io::Cursor::new(data)
        };

        let local_drives = self.app.infra.drives.snapshot();
        let (meta_dir, file_path) = self.mrf_location();

        for local_drive in local_drives.iter().flatten() {
            let mut reader = new_reader();
            let error = local_drive.create_file(ctx, String::new(), StoragePath::new(meta_dir.clone(), file_path.clone()), FileSource { size: -1, reader: &mut reader }).await;
            if error.is_ok() {
                break;
            }
        }
    }

    /// save mrf entries to nodenamehex.bin
    pub async fn save_mrf_entries(&self, ctx: &Ctx, entries: &HashMap<String, MRFReplicateEntry>) {
        self.stats.mrf_stats.last_failed_count.store(entries.len() as u64, Ordering::SeqCst);
        if entries.is_empty() {
            return;
        }

        let entries = MRFReplicateEntries {
            entries: entries.clone(),
            version: MRF_META_VERSION,
        };

        self.persist_to_drive(ctx, entries).await;
    }

    /// load mrf entries from disk
    /// An unreadable file is an empty backlog, so this cannot fail.
    pub async fn load_mrf(&self) -> MRFReplicateEntries {
        let local_drives = self.app.infra.drives.snapshot();
        let (meta_dir, file_path) = self.mrf_location();

        for local_drive in local_drives.iter().flatten() {
            let Ok(stream) = local_drive.read_file_stream(&self.ctx, StoragePath::new(meta_dir.clone(), file_path.clone()), 0, -1).await else {
                continue;
            };
            let Ok(entries) = Self::read_mrf(stream).await else {
                continue;
            };

            // finally delete the file after processing mrf entries
            let _ = local_drive.delete(&self.ctx, meta_dir, file_path, DeleteOptions::default()).await;
            return entries;
        }

        MRFReplicateEntries::default()
    }

    /// Reads the file of the failed objects: a header of the format and the version, then the entries.
    pub(super) async fn read_mrf(mut stream: Box<dyn tokio::io::AsyncRead + Unpin + Send>) -> Result<MRFReplicateEntries> {
        // defer rc.Close(): dropped on return
        let mut header = [0u8; 4];
        // a stream that breaks is no data either
        let count = tokio::io::AsyncReadExt::read(&mut stream, &mut header).await.unwrap_or_default();
        if count != header.len() {
            return Err(anyhow!("replication mrf: no data"));
        }
        // Read resync meta header
        let format = u16::from_le_bytes([header[0], header[1]]);
        if format as i32 != MRF_META_FORMAT {
            return Err(anyhow!("replication mrf: unknown format: {format}"));
        }
        let version = u16::from_le_bytes([header[2], header[3]]);
        if version as i32 != MRF_META_VERSION {
            return Err(anyhow!("replication mrf: unknown version: {version}"));
        }

        // OK, parse data.
        // ignore any parsing errors, we do not care this file is generated again anyways.
        let mut rest: Vec<u8> = Vec::new();
        let _ = tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut rest).await;
        let mut parsed = MRFReplicateEntries::default();
        if parsed.unmarshal_msg(&rest).is_err() {
            return Ok(MRFReplicateEntries::default());
        }
        Ok(parsed)
    }

    pub async fn process_mrf(self: Arc<Self>) {
        let queue_timer = tokio::time::sleep(self.queue_interval());
        tokio::pin!(queue_timer);
        loop {
            tokio::select! {
                _ = &mut queue_timer => {
                    // skip healing if all targets are offline
                    if !self.all_targets_offline() {
                        self.heal_mrf_logged().await;
                    }
                    queue_timer.set(tokio::time::sleep(self.queue_interval()));
                }
                _ = self.ctx.cancelled() => {
                    return;
                }
            }
        }
    }

    fn queue_interval(&self) -> Duration {
        Duration::from_millis(self.mrf_queue_interval.load(Ordering::SeqCst))
    }

    pub(super) fn all_targets_offline(&self) -> bool {
        let targets = self.app.repl.targets().list_targets(&self.ctx, "", "");
        let offline = targets.iter().filter(|target| self.app.repl.bucket_target_sys.is_offline(&target.url())).count();
        targets.len() == offline
    }

    pub(super) async fn heal_mrf_logged(self: &Arc<Self>) {
        self.queue_mrf_heal().await;
    }

    /// process sends error logs to the heal channel for an attempt to heal replication.
    pub async fn queue_mrf_heal(self: &Arc<Self>) {
        let _g = self.mrf_mu.lock().await;

        let mrf_rec = self.load_mrf().await;

        // queue replication heal in a goroutine to avoid holding up mrf save routine
        let pool = self.clone();
        tokio::spawn(async move {
            for (version_id, entry) in mrf_rec.entries.iter() {
                pool.heal_mrf_entry(version_id, entry).await;
            }
        });
    }

    pub(super) async fn heal_mrf_entry(&self, version_id: &str, entry: &MRFReplicateEntry) {
        let ctx = self.ctx.with_timeout(Duration::from_secs(1)); // Do not waste more than a second on this.

        let res = self.obj_layer.get_object_info(&ctx, &entry.bucket, &entry.object, ObjectOptions {
            version_id: version_id.to_string(),
            ..Default::default()
        }).await;
        ctx.cancel();
        // TODO(port): Go returns the populated ObjectInfo together with the 405 error; Result<ObjectInfo> cannot carry both.
        let (object_info, err) = match res {
            Ok(object_info) => (object_info, None),
            Err(error) => (object_info_of_err(&error).unwrap_or_default(), Some(error)),
        };
        if err.is_some() && !is_valid_marker(err.as_ref(), &object_info, version_id, entry) {
            return;
        }

        queue_replication_heal(self.app, &self.ctx, &entry.bucket, object_info, entry.retry_count).await;
    }
}
