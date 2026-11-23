use crate::*;
use crate::prelude::*;
use s3lite_time::Timestamp;
use crate::admin_types;

/// The trace of the replication of one object by a resync.
pub(super) struct ResyncTrace {
    pub(super) app: &'static AppState,

    pub(super) host: HostPorts<'static>,
    pub(super) resync_id: String,
    pub(super) path: String,
    pub(super) started: std::time::Instant,
    pub(super) started_utc: Timestamp,
}

impl ResyncTrace {
    /// Publishes the trace of the object of the given size, when somebody listens.
    pub(super) fn publish(&self, size: i64, err: Option<&Error>) {
        let duration = self.started.elapsed();
        if self.app.tele.trace.num_subscribers(admin_types::TRACE_REPLICATION_RESYNC) == 0 {
            return;
        }
        self.app.tele.trace.publish(admin_types::TraceInfo {
            trace_type: admin_types::TRACE_REPLICATION_RESYNC,
            time: self.started_utc,
            node_name: self.host.node.local_node_name(),
            func_name: format!("replication.(resyncID={})", self.resync_id),
            duration,
            path: self.path.clone(),
            error: err.map(ToString::to_string).unwrap_or_default(),
            bytes: size,
            ..Default::default()
        });
    }
}
