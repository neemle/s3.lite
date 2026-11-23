
/// The outcome of reading a data usage cache object.
pub(super) enum CacheRead {
    /// The object does not exist.
    Missing,
    /// The object could not be read for lack of quorum or a storage error.
    Unavailable,
    /// The object was read; `failed` when its content could not be decoded.
    Read { failed: bool },
}

impl CacheRead {
/// An unreadable or undecodable cache is tried again, a missing one is not.
    pub(super) fn should_retry(&self) -> bool {
        match self {
            Self::Missing => false,
            Self::Unavailable => true,
            Self::Read { failed } => *failed,
        }
    }
}
