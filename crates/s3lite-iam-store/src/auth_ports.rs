//! The collaborators the IAM system reads from its `AuthCtx` (the context slices it was built over), named by what they are:
//! the crate code asks the context for them here instead of reaching into the slices field by field.
#![warn(unused_must_use)]
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{AuthCtx, IamHandle, PolicySysHandle, Svc, kms};
use s3lite_service_core::cmd::hub_ports::{KmsAccess, NotificationHandle, SiteReplicationHandle};
use s3lite_service_core::cmd::site_replication_types::SiteReplicatorCred;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use parking_lot::RwLock as PLRwLock;
use std::sync::LazyLock;
use crate::internal::config::identity::plugin as idplugin;
use crate::internal::config::policy::plugin as polplugin;

pub trait AuthPorts<'a> {
    fn active_cred(&self) -> &'a LazyLock<PLRwLock<crate::internal::auth::Credentials>>;
    fn iam_sys(&self) -> &'a Svc<dyn IamHandle>;
    fn authz_plugin(&self) -> Option<std::sync::Arc<polplugin::AuthZPlugin>>;
    fn authn_plugin(&self) -> Option<std::sync::Arc<idplugin::AuthNPlugin>>;
    fn notification_sys(&self) -> &'a Svc<dyn NotificationHandle>;
    fn site_replication_sys(&self) -> &'a LazyLock<Svc<dyn SiteReplicationHandle>>;
    fn site_replicator_cred(&self) -> &'a LazyLock<SiteReplicatorCred>;
    fn policy_sys(&self) -> &'a Svc<dyn PolicySysHandle>;
    fn local_node_name(&self) -> String;
    fn is_dist_erasure(&self) -> bool;
    fn kms(&self) -> Option<std::sync::Arc<crate::internal::kms::KMS>>;
}

impl<'a> AuthPorts<'a> for AuthCtx<'a> {
    fn active_cred(&self) -> &'a LazyLock<PLRwLock<crate::internal::auth::Credentials>> {
        &self.iam.active_cred
    }
    fn iam_sys(&self) -> &'a Svc<dyn IamHandle> {
        &self.iam.iam_sys
    }
    fn authz_plugin(&self) -> Option<std::sync::Arc<polplugin::AuthZPlugin>> {
        self.iam.authz_plugin()
    }
    fn authn_plugin(&self) -> Option<std::sync::Arc<idplugin::AuthNPlugin>> {
        self.iam.authn_plugin()
    }
    fn notification_sys(&self) -> &'a Svc<dyn NotificationHandle> {
        &self.notify.notification_sys
    }
    fn site_replication_sys(&self) -> &'a LazyLock<Svc<dyn SiteReplicationHandle>> {
        &self.repl.site_replication_sys
    }
    fn site_replicator_cred(&self) -> &'a LazyLock<SiteReplicatorCred> {
        &self.repl.site_replicator_cred
    }
    fn policy_sys(&self) -> &'a Svc<dyn PolicySysHandle> {
        &self.buckets.policy_sys
    }
    fn local_node_name(&self) -> String {
        self.host.node.local_node_name()
    }
    fn is_dist_erasure(&self) -> bool {
        self.host.node.is_dist_erasure()
    }
    fn kms(&self) -> Option<std::sync::Arc<crate::internal::kms::KMS>> {
        self.host.kms.kms()
    }
}
