use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::admin_types;
use s3lite_time::Timestamp;

// ScanShared is what the scans of the sets of all pools share.
pub(super) struct ScanShared {
    pub(super) ctx: Ctx,
    pub(super) all_buckets: Vec<BucketInfo>,
    // The latest data usage cache of each set, in the order of the sets of the pools.
    pub(super) results: parking_lot::Mutex<Vec<DataUsageCache>>,
    pub(super) first_err: parking_lot::Mutex<Option<Error>>,
}

impl ScanShared {
// Scans one set; its updates are collected into its slot of the results.
    pub(super) async fn scan_set(&self, index: usize, set: &ErasureObjects, want_cycle: u32, heal_scan_mode: admin_types::HealScanMode) {
        let (updates_tx, mut updates_rx) = tokio::sync::mpsc::channel::<DataUsageCache>(1);
        // Start update collector.
        let collector = async {
            while let Some(info) = updates_rx.recv().await {
                self.results.lock()[index] = info;
            }
        };
        // Start scanner. Blocks until done.
        let scanner = async {
            let scanned = set.ns_scanner(&self.ctx, self.all_buckets.clone(), updates_tx, ScanCycle { want_cycle, heal_scan_mode }).await;
            if let Err(err) = scanned {
                scanner_log_if(&self.ctx, Some(&err), &[]);
                self.first_err.lock().get_or_insert(err);
                // Cancel remaining...
                self.ctx.cancel();
            }
        };
        tokio::join!(collector, scanner);
    }

// We need to merge since we will get the same buckets from each pool.
    // Therefore to get the exact bucket sizes we must merge before we can convert.
    async fn send_merged(&self, updates: &tokio::sync::mpsc::Sender<DataUsageInfo>, last_update: &mut Timestamp) {
        let snapshot = self.results.lock().clone();
        if snapshot.iter().any(|info| msgp::time_is_wire_zero(&info.info.last_update)) {
            // Not filled yet.
            return;
        }
        let mut all_merged = DataUsageCache { info: DataUsageCacheInfo { name: DATA_USAGE_ROOT.to_string(), ..Default::default() }, ..Default::default() };
        for info in snapshot {
            all_merged.merge(info);
        }
        if all_merged.root().is_some() && all_merged.info.last_update > *last_update {
            let _ = updates.send(all_merged.dui(&all_merged.info.name, &self.all_buckets)).await;
            *last_update = all_merged.info.last_update;
        }
    }

// Sends the merged results every 30 seconds, and a last time when it is told that the scans are done.
    pub(super) async fn update_until_done(&self, updates: &tokio::sync::mpsc::Sender<DataUsageInfo>, mut closer_rx: tokio::sync::mpsc::Receiver<tokio::sync::oneshot::Sender<()>>) {
        let mut update_ticker = tokio::time::interval(Duration::from_secs(30));
        update_ticker.tick().await;
        let mut last_update = Timestamp::default();
        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    return;
                }
                closer = closer_rx.recv() => {
                    self.send_merged(updates, &mut last_update).await;
                    if let Some(closer) = closer {
                        let _ = closer.send(()); // xioutil.SafeClose(v)
                    }
                    return;
                }
                _ = update_ticker.tick() => {
                    self.send_merged(updates, &mut last_update).await;
                }
            }
        }
    }

// Asks the updater for its last update, and waits for it.
    pub(super) async fn finish_updates(&self, closer: &tokio::sync::mpsc::Sender<tokio::sync::oneshot::Sender<()>>) {
        let (done, done_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::select! {
            sent = closer.send(done) => {
                if sent.is_ok() {
                    let _ = done_rx.await;
                }
            }
            _ = self.ctx.cancelled() => {
                self.first_err.lock().get_or_insert_with(|| anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
            }
        }
    }
}
