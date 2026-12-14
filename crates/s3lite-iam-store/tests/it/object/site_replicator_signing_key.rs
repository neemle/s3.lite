use super::admin_endpoints::temporary_credentials;
use anyhow::Result;
use s3lite_iam_store::internal::auth;
use s3lite_iam_store::internal::config::identity::{ldap, openid, tls};
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::ports::{iam::MappedPolicyKey, object::ObjectLayer};
use s3lite_sitepb::pb;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_time::Timestamp;
use s3lite_iam_store::domain::policy;
use parking_lot::RwLock;
use std::{collections::HashMap, sync::Arc, time::Duration};

mod site_group_member_tests;
mod iam_without_key_tests;
mod site_replicator_tests;
mod unavailable_key_children_tests;

use site_group_member_tests::{NOT_ASKED, ReplicatorKeyUnavailable, SiteGroupMember};
use iam_without_key_tests::{IamWithoutReplicatorKey, NOT_READ};
