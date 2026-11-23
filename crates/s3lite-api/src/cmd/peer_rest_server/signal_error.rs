
// Signal service failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum SignalError {
    #[error("unsupported signal")]
    UnsupportedSignal,
}
