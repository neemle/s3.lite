//! The configured topology and site identity read by the replication workers.
use crate::admin_types;
use crate::cmd::*;
use crate::pkg::policy;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

mod site_topology_checks;
mod site_topology_handlers;
pub(in crate::cmd) use site_topology_checks::SiteTopology;
