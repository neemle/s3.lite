use crate::erasure_server_pool_migration::StopFn;
use s3lite_objects::object_layer_deps::ObjectLayerDeps;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{Type, log, runtime, tele};
use s3lite_service_core::cmd::hub_ports::{HostPorts, LifecycleSysHandle};
use s3lite_service_core::cmd::pools_types::RebalanceMetric;
use s3lite_types::cmd::{FileInfo, HTTPRangeSpecMethods};
use s3lite_types::prelude::Error;
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_xl_storage::host::XlStorageHost;
use std::time::Duration;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::hash;

#[derive(Clone, Debug, Default)]
pub struct PoolSpaceInfo {
    pub free: i64,
    pub total: i64,
    pub used: i64,
}

// for rebalance trace support
#[derive(Default)]
pub struct RebalanceMetrics {}

impl RebalanceMetrics {
    pub fn log(&self, deps: &ObjectLayerDeps, metric: RebalanceMetric, pool_idx: usize, paths: &[String]) -> StopFn {
        let start_time = Timestamp::now();
        let paths: Vec<String> = paths.to_vec();
        let (runtime, tele) = (deps.host, deps.tele);
        Box::new(move |size: i64, err: Option<&Error>| {
            let duration = (Timestamp::now() - start_time).to_std().unwrap_or_default();
            if tele.trace.num_subscribers(admin_types::TRACE_REBALANCE) > 0 {
                tele.trace.publish(rebalance_trace(runtime, RebalanceStep { metric, pool_idx, start_time, duration, err, path: &paths.join(" "), size }));
            }
        })
    }
}

// Rebalance failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum RebalanceError {
    #[error("source and destination pool are the same")]
    SrcDstPoolSame,
}

// rebalanceSrcReader adapts the (async) GetObjectReader that rebalanceObject streams from to the sync
// reader hash::NewReader reads from. `left` limits the bytes read (Go: io.LimitReader(gr, n)); a negative
// value reads to the end. The caller keeps the GetObjectReader (and closes it) and uses the hash reader
// only while it is alive, as in Go where both share the pointer.
pub struct RebalanceSrcReader {
    gr: *mut GetObjectReader,
    left: i64,
}

impl RebalanceSrcReader {
    pub fn new(gr: &mut GetObjectReader, limit: i64) -> RebalanceSrcReader {
        RebalanceSrcReader { gr: gr as *mut GetObjectReader, left: limit }
    }
}

impl std::io::Read for RebalanceSrcReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut n = buffer.len();
        if self.left >= 0 {
            if self.left == 0 {
                return Ok(0);
            }
            n = n.min(self.left as usize);
        }
        let gr = unsafe { &mut *self.gr };
        let k = s3lite_rt::block_on(tokio::io::AsyncReadExt::read(gr, &mut buffer[..n]))?;
        if self.left >= 0 {
            self.left -= k as i64;
        }
        Ok(k)
    }
}

impl hash::AnyReader for RebalanceSrcReader {}

// versionsSorter sorts FileInfo slices by version.
//
//msgp:ignore versionsSorter
pub struct VersionsSorter<'a>(pub &'a mut Vec<FileInfo>);

impl<'a> VersionsSorter<'a> {
    pub fn reverse(&mut self) {
        self.0.sort_by(|left, right| left.mod_time.cmp(&right.mod_time));
    }
}

// What one finished rebalance step reports to the trace subscribers.
pub struct RebalanceStep<'a> {
    metric: RebalanceMetric,
    pool_idx: usize,
    start_time: Timestamp,
    duration: Duration,
    err: Option<&'a Error>,
    path: &'a str,
    size: i64,
}

fn rebalance_trace(runtime: HostPorts<'_>, step: RebalanceStep<'_>) -> admin_types::TraceInfo {
    admin_types::TraceInfo {
        trace_type: admin_types::TRACE_REBALANCE,
        time: step.start_time,
        node_name: runtime.node.local_node_name(),
        func_name: format!("rebalance.{} (pool-id={})", step.metric.string(), step.pool_idx),
        duration: step.duration,
        path: step.path.to_string(),
        error: step.err.map(ToString::to_string).unwrap_or_default(),
        bytes: step.size,
        ..Default::default()
    }
}

unsafe impl Send for RebalanceSrcReader {}
