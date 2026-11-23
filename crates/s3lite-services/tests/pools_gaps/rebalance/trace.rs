use s3lite_services::admin_types::TraceInfo;

/// The trace events of the rebalance that arrive until the guard is canceled.
pub(super) struct Trace {
    pub(super) events: tokio::sync::mpsc::Receiver<TraceInfo>,
    pub(super) stop: tokio_util::sync::CancellationToken,
}

impl Trace {
pub(super) fn collect(&mut self) -> Vec<TraceInfo> {
        self.stop.cancel();
        let mut seen = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            seen.push(event);
        }
        seen
    }
}
