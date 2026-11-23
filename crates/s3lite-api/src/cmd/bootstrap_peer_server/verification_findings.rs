use crate::prelude::*;

/// What the rounds of a verification have found out about the peers.
pub(crate) struct VerificationFindings {
    pub online_servers: usize,
    pub offline_endpoints: Vec<Error>,
    pub incorrect_configs: Vec<Error>,
}
