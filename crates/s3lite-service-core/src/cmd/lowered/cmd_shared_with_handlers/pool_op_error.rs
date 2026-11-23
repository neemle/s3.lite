
// PoolOpError - why a decommission or rebalance request is refused or stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PoolOpError {
    #[error("Decommission cannot be started, rebalance is already in progress")]
    DecommissionRebalanceAlreadyRunning,
    #[error("Rebalance cannot be started, decommission is already in progress")]
    RebalanceDecommissionAlreadyRunning,
    #[error("decommission is already in progress")]
    DecommissionAlreadyRunning,
    #[error("decommission is complete, please remove the servers from command-line")]
    DecommissionComplete,
    #[error("decommission is not in progress")]
    DecommissionNotStarted,
    #[error("rebalance not started")]
    RebalanceNotStarted,
}
