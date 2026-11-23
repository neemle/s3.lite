
// errBatchRotateMoving: the version is read from a pool that a decommission
// or a rebalance is moving.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the version is being moved to another pool; rotate it once the move is done")]
pub struct ErrBatchRotateMovingError;
