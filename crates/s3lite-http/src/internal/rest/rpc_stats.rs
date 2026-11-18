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

    pub tcpDialErrs: AtomicU64,
    pub tcpDialCount: AtomicU64,
    pub tcpDialTotalDur: AtomicU64,
    pub tcpTimeForFirstByteTotalDur: AtomicU64,
}

pub(crate) static globalStats: GlobalStats = GlobalStats {
    errs: AtomicU64::new(0),
    tcpDialErrs: AtomicU64::new(0),
    tcpDialCount: AtomicU64::new(0),
    tcpDialTotalDur: AtomicU64::new(0),
    tcpTimeForFirstByteTotalDur: AtomicU64::new(0),
};

/// RPCStats holds information about the DHCP/TCP metrics and errors
#[derive(Debug, Clone, Default)]
pub struct RPCStats {
    pub Errs: u64,

    pub DialAvgDuration: u64,
    pub TTFBAvgDuration: u64,
    pub DialErrs: u64,
}

/// GetRPCStats returns RPC stats, include calls errors and dhcp/tcp metrics
pub fn GetRPCStats() -> RPCStats {
    let mut s = RPCStats {
        Errs: globalStats.errs.load(Ordering::SeqCst),
        DialErrs: globalStats.tcpDialErrs.load(Ordering::SeqCst),
        ..Default::default()
    };
    let v = globalStats.tcpDialCount.load(Ordering::SeqCst);
    if v > 0 {
        s.DialAvgDuration = globalStats.tcpDialTotalDur.load(Ordering::SeqCst) / v;
        s.TTFBAvgDuration = globalStats.tcpTimeForFirstByteTotalDur.load(Ordering::SeqCst) / v;
    }
    s
}

/// Hooks equivalent to httptrace.ClientTrace; the transport is expected to call these.
#[expect(dead_code, reason = "httptrace hooks are attached to the request but the transport does not call them yet")]
pub(crate) struct ClientTrace {
    pub GotFirstResponseByte: Box<dyn Fn() + Send + Sync>,
    pub ConnectStart: Box<dyn Fn(&str, &str) + Send + Sync>,
    pub ConnectDone: Box<dyn Fn(&str, &str, Option<&anyhow::Error>) + Send + Sync>,
}

/// Return a function which update the global stats related to tcp connections
pub(crate) fn setupReqStatsUpdate(req: HttpRequest) -> (HttpRequest, Box<dyn FnOnce() + Send>) {
    let dialStart = Arc::new(AtomicI64::new(0));
    let dialEnd = Arc::new(AtomicI64::new(0));
    let start = Instant::now();
    let nowNanos = || -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0)
    };
    let ds_c = dialStart.clone();
    let de_c = dialEnd.clone();
    let trace = ClientTrace {
        GotFirstResponseByte: Box::new(move || {
            globalStats
                .tcpTimeForFirstByteTotalDur
                .fetch_add(start.elapsed().as_nanos() as u64, Ordering::SeqCst);
        }),
        ConnectStart: Box::new(move |_network, _addr| {
            ds_c.store(nowNanos(), Ordering::SeqCst);
        }),
        ConnectDone: Box::new(move |_network, _addr, err| {
            if err.is_none() {
                de_c.store(nowNanos(), Ordering::SeqCst);
            }
        }),
    };

    // TODO(port): httptrace.WithClientTrace(req.Context(), trace) - attach trace to the request
    let mut req = req;
    req.trace = Some(Arc::new(trace));

    (
        req,
        Box::new(move || {
            let ds = dialStart.load(Ordering::SeqCst);
            if ds > 0 {
                let de = dialEnd.load(Ordering::SeqCst);
                if de == 0 {
                    globalStats.tcpDialErrs.fetch_add(1, Ordering::SeqCst);
                } else if de >= ds {
                    globalStats.tcpDialCount.fetch_add(1, Ordering::SeqCst);
                    globalStats
                        .tcpDialTotalDur
                        .fetch_add((de - ds) as u64, Ordering::SeqCst);
                }
            }
        }),
    )
}
