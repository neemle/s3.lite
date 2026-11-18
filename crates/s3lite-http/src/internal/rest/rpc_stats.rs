//! PORT OF go-src/internal/rest/rpc-stats.go (86 lines)
#![warn(unused_must_use)]
use super::*;

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

// Copyright (c) 2015-2022 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

pub(crate) struct GlobalStats {
    pub errs: AtomicU64,

    pub tcp_dial_errs: AtomicU64,
    pub tcp_dial_count: AtomicU64,
    pub tcp_dial_total_dur: AtomicU64,
    pub tcp_time_for_first_byte_total_dur: AtomicU64,
}

pub(crate) static GLOBAL_STATS: GlobalStats = GlobalStats {
    errs: AtomicU64::new(0),
    tcp_dial_errs: AtomicU64::new(0),
    tcp_dial_count: AtomicU64::new(0),
    tcp_dial_total_dur: AtomicU64::new(0),
    tcp_time_for_first_byte_total_dur: AtomicU64::new(0),
};

/// RPCStats holds information about the DHCP/TCP metrics and errors
#[derive(Debug, Clone, Default)]
pub struct RPCStats {
    pub errs: u64,

    pub dial_avg_duration: u64,
    pub ttfb_avg_duration: u64,
    pub dial_errs: u64,
}

/// GetRPCStats returns RPC stats, include calls errors and dhcp/tcp metrics
pub fn get_rpc_stats() -> RPCStats {
    let mut stats = RPCStats {
        errs: GLOBAL_STATS.errs.load(Ordering::SeqCst),
        dial_errs: GLOBAL_STATS.tcp_dial_errs.load(Ordering::SeqCst),
        ..Default::default()
    };
    let dial_count = GLOBAL_STATS.tcp_dial_count.load(Ordering::SeqCst);
    if dial_count > 0 {
        stats.dial_avg_duration = GLOBAL_STATS.tcp_dial_total_dur.load(Ordering::SeqCst) / dial_count;
        stats.ttfb_avg_duration = GLOBAL_STATS.tcp_time_for_first_byte_total_dur.load(Ordering::SeqCst) / dial_count;
    }
    stats
}

/// Hooks equivalent to httptrace.ClientTrace; the transport is expected to call these.
#[expect(dead_code, reason = "httptrace hooks are attached to the request but the transport does not call them yet")]
pub(crate) struct ClientTrace {
    pub got_first_response_byte: Box<dyn Fn() + Send + Sync>,
    pub connect_start: Box<dyn Fn(&str, &str) + Send + Sync>,
    pub connect_done: Box<dyn Fn(&str, &str, Option<&anyhow::Error>) + Send + Sync>,
}

/// When the connection of one request was started and when it was established (nanoseconds since the epoch, 0 = not yet).
#[derive(Default)]
struct DialTimes {
    start: AtomicI64,
    end: AtomicI64,
}

impl DialTimes {
    fn now_nanos() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_nanos() as i64).unwrap_or(0)
    }

    fn started(&self) {
        self.start.store(Self::now_nanos(), Ordering::SeqCst);
    }

    fn finished(&self, error: Option<&anyhow::Error>) {
        if error.is_none() {
            self.end.store(Self::now_nanos(), Ordering::SeqCst);
        }
    }

    /// Counts the dial into the process statistics: a failed one, or a successful one with its duration.
    fn record(&self) {
        let start = self.start.load(Ordering::SeqCst);
        if start <= 0 {
            return;
        }
        let end = self.end.load(Ordering::SeqCst);
        if end == 0 {
            GLOBAL_STATS.tcp_dial_errs.fetch_add(1, Ordering::SeqCst);
        } else if end >= start {
            GLOBAL_STATS.tcp_dial_count.fetch_add(1, Ordering::SeqCst);
            GLOBAL_STATS.tcp_dial_total_dur.fetch_add((end - start) as u64, Ordering::SeqCst);
        }
    }
}

/// Return a function which update the global stats related to tcp connections
pub(crate) fn setup_req_stats_update(request: HttpRequest) -> (HttpRequest, Box<dyn FnOnce() + Send>) {
    let dial = Arc::new(DialTimes::default());
    let start = Instant::now();
    let (on_start, on_done) = (dial.clone(), dial.clone());
    let trace = ClientTrace {
        got_first_response_byte: Box::new(move || {
            GLOBAL_STATS.tcp_time_for_first_byte_total_dur.fetch_add(start.elapsed().as_nanos() as u64, Ordering::SeqCst);
        }),
        connect_start: Box::new(move |_network, _address| on_start.started()),
        connect_done: Box::new(move |_network, _address, error| on_done.finished(error)),
    };

    // TODO(port): httptrace.WithClientTrace(req.Context(), trace) - attach trace to the request
    let mut request = request;
    request.trace = Some(Arc::new(trace));

    (request, Box::new(move || dial.record()))
}
