
// Site replication failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SrConfigError {
    #[error("unable to find site replication configuration")]
    MissingConfig,
}
