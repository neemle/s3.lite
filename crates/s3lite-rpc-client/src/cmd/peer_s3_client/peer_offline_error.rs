
// A peer that is marked offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PeerOfflineError {
    #[error("peer is offline")]
    PeerOffline,
}
