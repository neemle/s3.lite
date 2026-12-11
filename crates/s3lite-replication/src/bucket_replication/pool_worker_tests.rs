//! The workers of a replication pool: the counts a pool starts with, how a task reaches a worker
//! queue, and what the pool does with a task none of its queues could take.
use super::*;
use crate::*;
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::target_replication::capped;
use crate::bucket_replication::bucket_config_doubles_tests::{with_bucket_configs, BucketConfigs};
use crate::bucket_replication::object_doubles_tests::SourceObjects;
use crate::bucket_replication::target_workflow_tests::app_with_events;
use crate::internal::bucket::replication;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::usage::DeletedObject;
use std::sync::atomic::{AtomicI32, Ordering};

mod pool_workers_sizes;
mod pool_workers_queues;
use pool_workers_sizes::{delete_task, fill, idle_queue, object_task, pool};
