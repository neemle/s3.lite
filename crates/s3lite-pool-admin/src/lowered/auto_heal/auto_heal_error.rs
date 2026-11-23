
// Auto heal failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum AutoHealError {
    #[error("some items failed to heal, we will retry healing this drive again")]
    RetryHealing,
}
