use crate::{BatchJobReplicateCredentials, BatchJobReplicateSource, BatchJobReplicateTarget};

/// The remote end of a replication job: where its client connects and how it signs in.
#[derive(Clone, Copy)]
pub struct RemoteEndpoint<'a> {
    pub(super) endpoint: &'a str,
    pub(super) credentials: &'a BatchJobReplicateCredentials,
    pub(super) path_style: &'a str,
}

impl<'a> RemoteEndpoint<'a> {
pub fn of_source(source: &'a BatchJobReplicateSource) -> Self {
        RemoteEndpoint { endpoint: &source.endpoint, credentials: &source.creds, path_style: &source.path }
    }

pub fn of_target(target: &'a BatchJobReplicateTarget) -> Self {
        RemoteEndpoint { endpoint: &target.endpoint, credentials: &target.creds, path_style: &target.path }
    }
}

#[cfg(test)]
#[path = "remote_endpoint_tests.rs"]
mod remote_endpoint_tests;
