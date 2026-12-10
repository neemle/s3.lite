use anyhow::Result;
use parking_lot::RwLock;
use s3lite_admin_types as admin_types;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use s3lite_ports::hubs::iam::*;
use s3lite_ports::ports::{iam::MappedPolicyKey, object::ObjectLayer};
use s3lite_service_core::cmd::{AppState, IamRevisionProtocol};
use s3lite_service_core::internal::config::identity::{ldap, openid, tls};
use s3lite_sitepb::pb::IamRevisionsReply;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{
    IAMUserType, MappedPolicy, NewServiceAccountOpts, PolicyDoc, UpdateServiceAccountOpts, UserIdentity, UsersSysType,
};
use std::{collections::HashMap, sync::Arc, time::Duration};

#[derive(Default)]
pub(super) struct IamMetricsHandle {
    pub(super) revocation_records: Option<usize>,
    pub(super) last_refresh: u64,
    pub(super) last_duration_ms: u64,
    pub(super) refresh_successes: u64,
    pub(super) refresh_failures: u64,
    pub(super) scrape_policy: Option<ScrapePolicy>,
}

pub(super) struct ScrapePolicy {
    pub(super) allow: bool,
    pub(super) checks: Arc<parking_lot::Mutex<Vec<policy::Args>>>,
}

s3lite_service_core::impl_hub_any!(IamMetricsHandle);

mod account_administration;
mod policy_and_reload_administration;
