
// Failures of moving object data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum DataMovementError {
    #[error("another pool holds a newer copy")]
    DataMovementSuperseded,
}
