use std::collections::HashMap;
use crate::admin_types;

/// What an unlink request from a peer takes out of the setup of this site.
pub(super) struct UnlinkPlan {
    pub(super) our_name: String,
    pub(super) endpoints: Vec<String>,
    pub(super) remaining_peers: HashMap<String, admin_types::PeerInfo>,
    pub(super) unlink_self: bool,
}
