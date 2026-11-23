use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use crate::admin_types;
use crate::erasure_server_pool::delete_marker::maximum_quorum;
use crate::erasure_server_pool::set_health::SetHealth;

// HealthReport collects the health of the erasure sets into the result of a health check.
pub(super) struct HealthReport<'a> {
    pub(super) ctx: Ctx,
    pub(super) options: &'a HealthOptions,
    pub(super) read_quorums: Vec<i32>,
    pub(super) write_quorums: Vec<i32>,
    pub(super) result: HealthResult,
}

impl<'a> HealthReport<'a> {
pub(super) fn new(ctx: Ctx, options: &'a HealthOptions, backend: &admin_types::BackendInfo, using_defaults: bool) -> HealthReport<'a> {
        let read_quorums = backend.standard_sc_data.clone();
        let write_quorums: Vec<i32> = backend.standard_sc_data.iter().map(|&data| if data == backend.standard_sc_parity { data + 1 } else { data }).collect();
        let result = HealthResult {
            healthy: true,
            healthy_read: true,
            write_quorum: maximum_quorum(&write_quorums),
            read_quorum: maximum_quorum(&read_quorums),
            // indicates if config was not initialized and we are using defaults on this node.
            using_defaults,
            ..Default::default()
        };
        HealthReport { ctx, options, read_quorums, write_quorums, result }
    }

pub(super) fn finish(self, drives_healing: i32) -> HealthResult {
        let mut result = self.result;
        if self.options.maintenance {
            result.healthy = result.healthy && drives_healing == 0;
            result.healthy_read = result.healthy_read && drives_healing == 0;
            result.healing_drives = drives_healing;
        }
        result
    }

pub(super) fn record_set(&mut self, pool_idx: usize, set_idx: usize, set: &SetHealth) {
        let (read_quorum, write_quorum) = (self.read_quorums[pool_idx], self.write_quorums[pool_idx]);
        let healthy = set.online >= write_quorum;
        let healthy_read = set.online >= read_quorum;
        self.result.es_health.push(HealthResultESHealth {
            maintenance: self.options.maintenance,
            set_id: set_idx as i32,
            pool_id: pool_idx as i32,
            healthy,
            healthy_read,
            healthy_drives: set.online,
            healing_drives: set.healing,
            read_quorum,
            write_quorum,
        });

        if !healthy && !self.options.no_logging {
            storage_log_if(&self.ctx,
                Some(&anyhow!("Write quorum could not be established on pool: {}, set: {}, expected write quorum: {}, drives-online: {}",
                    pool_idx, set_idx, write_quorum, set.online)), &[logger::FATAL_KIND]);
        }
        self.result.healthy = self.result.healthy && healthy;

        if !healthy_read && !self.options.no_logging {
            storage_log_if(&self.ctx,
                Some(&anyhow!("Read quorum could not be established on pool: {}, set: {}, expected read quorum: {}, drives-online: {}",
                    pool_idx, set_idx, read_quorum, set.online)), &[]);
        }
        self.result.healthy_read = self.result.healthy_read && healthy_read;
    }
}
