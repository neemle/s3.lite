use crate::cmd::LockRequesterInfo;
use std::collections::HashMap;

// PeerLocks holds server information result of one node
#[derive(Debug, Clone, Default)]
pub struct PeerLocks {
    pub addr: String,
    pub locks: HashMap<String, Vec<LockRequesterInfo>>,
}
