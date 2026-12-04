use crate::{admin_types, time_is_zero};
use std::collections::HashMap;
use s3lite_time::Timestamp;

#[cfg(test)]
#[path = "latest_peer_state_tests.rs"]
mod tests;

/// The state of the peer whose state was updated last.
#[derive(Default)]
pub(super) struct LatestPeerState {
    pub(super) deployment_id: String,
    pub(super) updated_at: Timestamp,
    pub(super) peers: HashMap<String, admin_types::PeerInfo>,
}

impl LatestPeerState {
pub(super) fn pick(peer_states: &HashMap<String, admin_types::SRStateInfo>) -> Self {
        let mut latest = Self::default();
        // In the order of the ids, so that the state that is taken does not depend on the order of the map.
        let mut states: Vec<(&String, &admin_types::SRStateInfo)> = peer_states.iter().collect();
        states.sort_by(|left, right| left.0.cmp(right.0));
        for (deployment_id, peer_state) in states {
            if time_is_zero(&latest.updated_at) || peer_state.updated_at > latest.updated_at {
                latest = Self { deployment_id: deployment_id.clone(), updated_at: peer_state.updated_at, peers: peer_state.peers.clone().into_iter().collect() };
            }
        }
        latest
    }

/// Whether the ILM expiry flags of the peers of `peer_state` are those of the latest state.
    pub(super) fn has_same_ilm_expiry_flags(&self, peer_state: &admin_types::SRStateInfo) -> bool {
        self.peers.iter().all(|(deployment_id, peer)| peer_state.peers.get(deployment_id).is_some_and(|known| known.replicate_ilm_expiry == peer.replicate_ilm_expiry))
    }
}
