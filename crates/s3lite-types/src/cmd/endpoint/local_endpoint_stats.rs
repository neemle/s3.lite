use crate::s3_client::pkg::set;

// LocalEndpointStats - what the local URL style endpoints of one pool look like.
pub(super) struct LocalEndpointStats {
    pub(super) count: usize,
    pub(super) host_set: set::StringSet,
    pub(super) port_set: set::StringSet,
}
