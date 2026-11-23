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

// Compact when this many subfolders in a single folder (even top level).

#[derive(Debug, Clone, Default)]
pub struct ReplicationConfig {
    pub config: Option<replication::Config>,
    pub remotes: Option<admin_types::BucketTargets>,
}

impl ReplicationConfig {
pub fn empty(&self) -> bool {
        self.config.is_none()
    }

pub fn replicate(&self, options: &replication::ObjectOpts) -> bool {
        self.config.as_ref().unwrap().replicate(options)
    }
}
