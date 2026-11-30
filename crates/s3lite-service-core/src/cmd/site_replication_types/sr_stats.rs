use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::atomic::AtomicI64;
use crate::cmd::site_replication_types::constants::SR_STATS_FIELDS;
use crate::cmd::site_replication_types::sr_metric::SRMetric;
use crate::cmd::site_replication_types::sr_status::SRStatus;
use crate::cmd::site_replication_types::sr_stats_on_wire::SrStatsOnWire;

// SRStats has replication stats at site level
// NOTE(port): not serde-derived (holds Arc<lock>); the shared fields are Arcs so a handle can be
// cloned into the trackEWMA task (Go: `go s.trackEWMA()` on the escaping &s).
#[derive(Clone)]
pub struct SRStats {
    // Total Replica size in bytes
    pub replica_size: Arc<AtomicI64>,
    // Total Replica received
    pub replica_count: Arc<AtomicI64>,
    pub status_by_deployment: Arc<PLRwLock<HashMap<String, SRStatus>>>, // json:"srStatusMap"

    pub moving_avg_ticker: Duration, // Ticker for calculating moving averages (time.NewTicker(2s))
    pub lock: Arc<PLRwLock<()>>,   // mutex for srStats
}

impl SRStats {
    pub fn update(&self, state: &ReplStat, deployment_id: &str) {
        let _write_guard = self.lock.write(); // defer sr.lock.Unlock()
        let mut statuses = self.status_by_deployment.write();
        let status = statuses.entry(deployment_id.to_string()).or_insert_with(|| SRStatus {
            xfer_rate_lrg: Some(new_xfer_stats()),
            xfer_rate_sml: Some(new_xfer_stats()),
            ..Default::default()
        });
        status.endpoint = state.endpoint.clone();
        status.secure = state.secure;
        if state.completed {
            status.replicated_size += state.transfer_size;
            status.replicated_count += 1;
            if state.transfer_duration > Duration::ZERO {
                status.latency.update(state.transfer_size, state.transfer_duration);
                status.update_xfer_rate(state.transfer_size, state.transfer_duration);
            }
        } else if state.failed {
            status.failed.addsize(state.transfer_size, state.err.as_ref());
        }
    }

    pub fn get(&self, replication: &ReplState) -> HashMap<String, SRMetric> {
        let endpoint_health = replication.bucket_target_sys.read().clone().unwrap().health_stats();

        let _read_guard = self.lock.read(); // defer sr.lock.RUnlock()
        let statuses = self.status_by_deployment.read();
        statuses.iter().map(|(deployment_id, status)| (deployment_id.clone(), status.to_metric(deployment_id, &endpoint_health))).collect()
    }
}

impl SRStats {
    pub fn track_ewma(&self) -> impl std::future::Future<Output = ()> + '_ {
        self.track_ewma_until(&GLOBAL_CONTEXT)
    }

    pub(super) async fn track_ewma_until(&self, ctx: &Ctx) {
        let mut ticker = tokio::time::interval(self.moving_avg_ticker);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    self.update_moving_avg();
                }
                _ = ctx.cancelled() => {
                    return;
                }
            }
        }
    }

    pub fn update_moving_avg(&self) {
        let _write_guard = self.lock.write(); // defer sr.lock.Unlock()
        for status in self.status_by_deployment.read().values() {
            status.xfer_rate_lrg.as_ref().unwrap().measure.as_ref().unwrap().update_exponential_moving_average(Timestamp::now());
            status.xfer_rate_sml.as_ref().unwrap().measure.as_ref().unwrap().update_exponential_moving_average(Timestamp::now());
        }
    }
}

// PORTED(msgp): SRStats (Go: map of 3; M is map[string]*SRStatus: a nil entry is dropped on decode). The Rust
// struct keeps the shared fields behind Arc handles, so both directions go through them; the unexported
// ticker and lock are not part of the wire form.
impl SRStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size.load(std::sync::atomic::Ordering::SeqCst));
        output = msgp::append_string(output, "ReplicaCount");
        output = msgp::append_int64(output, self.replica_count.load(std::sync::atomic::Ordering::SeqCst));
        output = msgp::append_string(output, "M");
        let statuses = self.status_by_deployment.read();
        msgp::append_map_of(output, statuses.iter(), |output, deployment| Ok(msgp::append_string(output, deployment)), |output, status| status.marshal_msg(output))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler: a field the message does not carry keeps its value.
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut wire = SrStatsOnWire::default();
        let rest = msgp::read_map_fields(&mut wire, bytes, SR_STATS_FIELDS)?;
        if let Some(size) = wire.replica_size {
            self.replica_size.store(size, std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(count) = wire.replica_count {
            self.replica_count.store(count, std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(statuses) = wire.statuses {
            *self.status_by_deployment.write() = statuses;
        }
        Ok(rest)
    }
}

#[cfg(test)]
#[path = "sr_stats_tests.rs"]
mod sr_stats_tests;
