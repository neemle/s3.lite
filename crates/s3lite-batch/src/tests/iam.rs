use anyhow::{Result, anyhow};
use parking_lot::RwLock;
use s3lite_admin_types as admin_types;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use s3lite_ports::hubs::iam::*;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{AppState, IamRevisionProtocol};
use s3lite_service_core::internal::config::identity::{ldap, openid, tls};
use s3lite_sitepb::pb::IamRevisionsReply;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{
    IAMUserType, MappedPolicy, NewServiceAccountOpts, PolicyDoc, UpdateServiceAccountOpts, UserIdentity, UsersSysType,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::BatchJobPrincipal;
use crate::PeerError;
use crate::batch_policy_port::{BatchPolicySnapshotHandle, IamBatchPolicies, IamBatchSlots};

mod test_iam_tests;
mod batch_policies_tests;

pub(crate) use test_iam_tests::TestIam;
pub(crate) use batch_policies_tests::{
    TestBatchPolicies,
    state_with_batch_authz,
    state_with_policies,
};
