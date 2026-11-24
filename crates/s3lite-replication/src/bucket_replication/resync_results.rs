use crate::*;

/// resyncResults consumes the per-object outcomes produced by the resync worker
/// pool and applies each to the in-memory resync status via apply. It centralizes
/// the finalization ordering so a status persisted after finish() returns always
/// reflects every result.
pub struct ResyncResults {
    pub ch: Option<tokio::sync::mpsc::Sender<TargetReplicationResyncStatus>>,
    pub wg: Option<tokio::task::JoinHandle<()>>, // sync.WaitGroup for the consumer goroutine
}

impl ResyncResults {
    /// finish shuts the resync pipeline down in an order that guarantees a status
    /// persisted afterwards reflects every result. It first closes the worker input
    /// channels and waits for the producer workers to exit, so none can send on a
    /// closed result channel (a hazard on early-return paths) and every submitted
    /// result is delivered (a result a worker discards on cancellation is
    /// intentionally not); only then does it close the result channel and wait for
    /// the consumer to apply the last buffered result.
    pub async fn finish(&mut self, workers: &mut Vec<Option<tokio::sync::mpsc::Sender<ReplicateObjectInfo>>>, worker_wg: &mut Vec<tokio::task::JoinHandle<()>>) {
        for i in 0..workers.len() {
            workers[i] = None; // xioutil.SafeClose(workers[i])
        }
        for worker in worker_wg.drain(..) {
            let _ = worker.await;
        }
        self.ch = None; // xioutil.SafeClose(rr.ch)
        if let Some(wg) = self.wg.take() {
            let _ = wg.await;
        }
    }
}

#[cfg(test)]
mod tests;
