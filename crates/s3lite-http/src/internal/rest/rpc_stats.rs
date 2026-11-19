//! The process-wide counters of the REST clients: calls that failed on the network.
#![warn(unused_must_use)]
use std::sync::atomic::{AtomicU64, Ordering};

static ERRORS: AtomicU64 = AtomicU64::new(0);

/// A call (or the body of its answer) failed on the network.
pub(crate) fn count_error() {
    ERRORS.fetch_add(1, Ordering::SeqCst);
}

/// RPCStats holds the counters of the REST clients. The dial and first-byte figures are not measured (the transport reports
/// no timings): they are zero.
#[derive(Debug, Clone, Default)]
pub struct RPCStats {
    pub errs: u64,

    pub dial_avg_duration: u64,
    pub ttfb_avg_duration: u64,
    pub dial_errs: u64,
}

/// GetRPCStats returns the RPC stats.
pub fn get_rpc_stats() -> RPCStats {
    RPCStats { errs: ERRORS.load(Ordering::SeqCst), ..Default::default() }
}
