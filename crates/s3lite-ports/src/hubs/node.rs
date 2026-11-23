//! Process facts of this node as narrow read ports (DOS-106): who the node is, how the deployment runs, how it is reached and
//! which drives and domains it serves. A service that needs one of these gets the trait (or a [`ConfigView`] of a setting)
//! from its constructor; the process state implements them over the cells the boot code fills, so a test hands a fake
//! instead of writing the global state. At most five methods per trait; `NodeFacts` only aggregates them for the holders
//! of the process state (a `&dyn NodeFacts` upcasts to each narrow trait).
//!
//! [`ConfigView`]: super::runtime::ConfigView
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::endpoint::{EndpointServerPools, ProxyEndpoint};

/// Who this node is: its name, its deployment and the names it stores internal data under.
pub trait NodeIdentity: Send + Sync {
    /// `host:port` of this node as the endpoints name it (empty until the endpoints are known).
    fn local_node_name(&self) -> String;
    /// The hex form of the node name (host id of response headers).
    fn local_node_name_hex(&self) -> String;
    /// The unique id of the deployment (empty until the format has been read).
    fn deployment_id(&self) -> String;
    /// The system directory name of the deployment and the volume names derived from it.
    fn sys_dirs(&self) -> SysDirs;
    /// The prefix of internal metadata keys of the deployment.
    fn meta_prefix(&self) -> MetaPrefix;
}

/// How the deployment runs.
pub trait DeploymentMode: Send + Sync {
    fn is_dist_erasure(&self) -> bool;
    fn is_erasure(&self) -> bool;
    fn is_erasure_sd(&self) -> bool;
    /// The server code goes through the testing path.
    fn is_testing(&self) -> bool;
    /// Started in a CI/CD run (small buffers, relaxed checks).
    fn is_cicd(&self) -> bool;
}

/// How the node is reached.
pub trait TransportFacts: Send + Sync {
    fn is_tls(&self) -> bool;
    fn srv_port(&self) -> String;
    /// `host:port` the node listens on.
    fn srv_addr(&self) -> String;
    /// The host endpoint the node was told to advertise (empty when none).
    fn srv_endpoint(&self) -> String;
    /// The host that was passed with `--address`.
    fn srv_host(&self) -> String;
}

/// The drives and the domains the deployment serves.
pub trait ClusterTopology: Send + Sync {
    fn endpoints(&self) -> EndpointServerPools;
    fn proxy_endpoints(&self) -> Vec<ProxyEndpoint>;
    /// The domain names the S3 API answers for (virtual host style).
    fn domain_names(&self) -> Vec<String>;
    /// Whether `id` is the hex form of the name of a node of this deployment (the local node included).
    fn is_node_name_hex(&self, id: &str) -> bool;
}

/// Records what the boot code of the object layer learns about the deployment (the id is in the format on the drives).
pub trait DeploymentRecorder: Send + Sync {
    fn record_deployment_id(&self, id: &str);
}

/// All the process facts of a node: what the holder of the process state offers; consumers ask for the narrow traits.
pub trait NodeFacts: NodeIdentity + DeploymentMode + TransportFacts + ClusterTopology {}

impl<T: NodeIdentity + DeploymentMode + TransportFacts + ClusterTopology> NodeFacts for T {}

/// A node whose facts are fixed values (tests, tools and standalone layers): the same ports without the process state.
#[derive(Clone, Default)]
pub struct FixedNodeFacts {
    pub local_node_name: String,
    pub deployment_id: String,
    pub is_dist_erasure: bool,
    pub is_erasure: bool,
    pub is_tls: bool,
    pub srv_port: String,
    pub endpoints: EndpointServerPools,
    pub domain_names: Vec<String>,
    pub sys_dirs: Option<SysDirs>,
}

impl NodeIdentity for FixedNodeFacts {
    fn local_node_name(&self) -> String {
        self.local_node_name.clone()
    }
    fn local_node_name_hex(&self) -> String {
        self.local_node_name.bytes().map(|byte| format!("{byte:02x}")).collect()
    }
    fn deployment_id(&self) -> String {
        self.deployment_id.clone()
    }
    fn sys_dirs(&self) -> SysDirs {
        self.sys_dirs.clone().unwrap_or_else(SysDirs::standard)
    }
    fn meta_prefix(&self) -> MetaPrefix {
        MetaPrefix::default()
    }
}

impl DeploymentMode for FixedNodeFacts {
    fn is_dist_erasure(&self) -> bool {
        self.is_dist_erasure
    }
    fn is_erasure(&self) -> bool {
        self.is_erasure
    }
    fn is_erasure_sd(&self) -> bool {
        false
    }
    fn is_testing(&self) -> bool {
        true
    }
    fn is_cicd(&self) -> bool {
        false
    }
}

impl TransportFacts for FixedNodeFacts {
    fn is_tls(&self) -> bool {
        self.is_tls
    }
    fn srv_port(&self) -> String {
        self.srv_port.clone()
    }
    fn srv_addr(&self) -> String {
        format!(":{}", self.srv_port)
    }
    fn srv_endpoint(&self) -> String {
        String::new()
    }
    fn srv_host(&self) -> String {
        String::new()
    }
}

impl ClusterTopology for FixedNodeFacts {
    fn endpoints(&self) -> EndpointServerPools {
        self.endpoints.clone()
    }
    fn proxy_endpoints(&self) -> Vec<ProxyEndpoint> {
        Vec::new()
    }
    fn is_node_name_hex(&self, _id: &str) -> bool {
        false
    }
    fn domain_names(&self) -> Vec<String> {
        self.domain_names.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_facts_answer_through_the_narrow_ports_and_the_aggregate() {
        let facts = FixedNodeFacts { local_node_name: "n1:9000".into(), deployment_id: "dep".into(), is_dist_erasure: true, srv_port: "9000".into(), ..Default::default() };
        let all: &dyn NodeFacts = &facts;
        let identity: &dyn NodeIdentity = all;
        let mode: &dyn DeploymentMode = all;
        let transport: &dyn TransportFacts = all;
        assert_eq!(identity.local_node_name(), "n1:9000");
        assert_eq!(identity.local_node_name_hex(), "6e313a39303030");
        assert_eq!(identity.deployment_id(), "dep");
        assert!(mode.is_dist_erasure() && !mode.is_erasure() && mode.is_testing());
        assert_eq!(transport.srv_addr(), ":9000");
        assert!(all.endpoints().0.is_empty() && all.domain_names().is_empty() && all.proxy_endpoints().is_empty());
    }
}
