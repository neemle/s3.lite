//! A directory double for the core callers of IAM. Unexpected calls fail so tests exercise the intended port.
use crate::cmd::{AppState, IamError, IamRevisionProtocol};
use crate::internal::config::identity::{ldap, openid, tls};
use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use s3lite_admin_types as admin_types;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use s3lite_ports::hubs::iam::*;
use s3lite_ports::ports::{iam::MappedPolicyKey, object::ObjectLayer};
use s3lite_sitepb::pb::IamRevisionsReply;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{
    IAMUserType, MappedPolicy, NewServiceAccountOpts, PolicyDoc, UpdateServiceAccountOpts, UserIdentity, UsersSysType,
};
use std::{collections::HashMap, sync::Arc, time::Duration};

mod iam_directory_accounts;
mod iam_directory_policies_and_ldap;
pub(super) use iam_directory_accounts::{TestDirectory};
