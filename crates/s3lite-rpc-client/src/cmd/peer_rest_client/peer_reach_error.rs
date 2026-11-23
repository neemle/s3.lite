
// A peer that cannot be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PeerReachError {
    /// The peer is down or unreachable (a network error on a peer REST call).
    #[error("peer is not reachable")]
    PeerNotReachable,
}
