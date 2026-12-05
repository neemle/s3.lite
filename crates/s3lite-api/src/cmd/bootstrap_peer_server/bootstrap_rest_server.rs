use crate::cmd::*;
use crate::internal::grid;
use crate::cmd::bootstrap_peer_server::ServerSystemConfig;
use crate::cmd::bootstrap_peer_server::get_server_system_cfg;

// To abstract a node over network.
pub(crate) struct BootstrapRESTServer {
    pub rt: HostPorts<'static>,
}

impl BootstrapRESTServer {
pub(crate) fn verify_handler(&self, _params: &mut grid::MSS) -> (ServerSystemConfig, Option<grid::RemoteErr>) {
        (get_server_system_cfg(&self.rt.node.endpoints(), &self.rt.node.sys_dirs(), self.rt.node.meta_prefix(), s3lite_kernel::domain::kernel::vendor::active()), None)
    }
}
