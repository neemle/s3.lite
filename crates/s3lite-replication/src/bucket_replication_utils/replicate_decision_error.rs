
// Replicate decision failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ReplicateDecisionError {
    #[error("ReplicateDecision has invalid format")]
    InvalidFormat,
}
