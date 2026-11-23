use crate::cmd::*;
use crate::prelude::*;
use std::sync::LazyLock;
use rand::RngExt;
use md5::Digest;
use s3lite_ctx::Ctx;
use crate::pkg::{env, set};
use crate::internal::{grid, logger};
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use crate::cmd::bootstrap_peer_server::server_system_config::ServerSystemConfig;
use crate::cmd::bootstrap_peer_server::binary_checksum::get_server_system_cfg;

// To abstract a node over network.
pub(crate) struct BootstrapRESTServer {
    pub rt: HostPorts<'static>,
}

impl BootstrapRESTServer {
pub(crate) fn verify_handler(&self, _params: &mut grid::MSS) -> (ServerSystemConfig, Option<grid::RemoteErr>) {
        (get_server_system_cfg(&self.rt.node.endpoints(), &self.rt.node.sys_dirs(), self.rt.node.meta_prefix()), None)
    }
}
