use crate::cmd::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use crate::{admin_types, s3_client};
use crate::internal::{amztime, auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::internal::config::storageclass;
use crate::s3_client::pkg::{encrypt, tags};
use chrono::{DateTime, Utc};
use crate::admin_types::ProxyMetric;
use crate::cmd::replication_types::replicated_target_info::ReplicatedTargetInfo;
use crate::cmd::replication_types::put_replication::clone_err;

#[derive(Default)]
pub struct ReplStat {
    pub arn: String,
    pub completed: bool,
    pub pending: bool,
    pub failed: bool,
    pub op_type: replication::Type,
    // transfer size
    pub transfer_size: i64,
    // transfer duration
    pub transfer_duration: Duration,
    pub endpoint: String,
    pub secure: bool,
    pub err: Option<Error>,
}

impl Clone for ReplStat {
    fn clone(&self) -> Self {
        ReplStat {
            arn: self.arn.clone(),
            completed: self.completed,
            pending: self.pending,
            failed: self.failed,
            op_type: self.op_type,
            transfer_size: self.transfer_size,
            transfer_duration: self.transfer_duration,
            endpoint: self.endpoint.clone(),
            secure: self.secure,
            err: clone_err(&self.err),
        }
    }
}

impl ReplStat {
    pub fn endpoint(&self) -> String {
        let rs = self;
        let mut scheme = "http";
        if rs.secure {
            scheme = "https";
        }
        scheme.to_string() + "://" + &rs.endpoint
    }

    /// The statistics of a target after a status change; empty when the change does not count.
    pub fn of_change(target: &ReplicatedTargetInfo, status: replication::StatusType, prev_status: replication::StatusType) -> Self {
        let mut stat = Self::default();
        let counted = if status == *replication::PENDING {
            target.op_type.is_data_replication() && prev_status != status
        } else if status == *replication::COMPLETED {
            target.op_type.is_data_replication()
        } else if status == *replication::FAILED {
            target.op_type.is_data_replication() && prev_status == *replication::PENDING
        } else {
            status == *replication::REPLICA && target.op_type == replication::OBJECT_REPLICATION_TYPE
        };
        if !counted {
            return stat;
        }
        let is_replica = status == *replication::REPLICA;
        stat.endpoint = if is_replica { String::new() } else { target.endpoint.clone() };
        stat.secure = !is_replica && target.secure;
        stat.transfer_size = target.size;
        stat.arn = target.arn.clone();
        stat.transfer_duration = if status == *replication::PENDING || is_replica { Duration::ZERO } else { target.duration };
        stat.op_type = target.op_type;
        stat.completed = status == *replication::COMPLETED;
        stat.pending = status == *replication::PENDING;
        stat.failed = status == *replication::FAILED;
        if stat.failed {
            stat.err = clone_err(&target.err);
        }
        stat
    }
}

#[cfg(test)]
#[path = "repl_stat_tests.rs"]
mod repl_stat_tests;
