use crate::admin_types;

/// The state of a peer before and after an edit request.
#[derive(Default)]
pub(super) struct PeerChange {
    pub(super) previous: admin_types::PeerInfo,
    pub(super) updated: admin_types::PeerInfo,
}
