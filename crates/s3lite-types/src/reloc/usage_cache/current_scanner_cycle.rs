use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use crate::reloc::usage_cache::{admin_types, msgp};
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_kernel::domain::kernel::{pathx, units};
use std::collections::{HashMap, HashSet};
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::prelude::Result;
use std::io::{Read, Write};

//msgp:encode ignore currentScannerCycle
//msgp:decode ignore currentScannerCycle

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "currentScannerCycle")]
pub struct CurrentScannerCycle {
    pub current: u64,
    pub next: u64,
    pub started: Timestamp,
    #[serde(rename = "cycleCompleted")]
    pub cycle_completed: Vec<Timestamp>,
}

impl CurrentScannerCycle {
pub fn msgsize(&self) -> usize {
        // upper bound estimate
        64 + self.cycle_completed.len() * 16
    }
}
