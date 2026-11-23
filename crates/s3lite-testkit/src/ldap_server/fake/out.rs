use std::time::Duration;

/// What a handler asks the connection loop to do.
pub enum Out {
    Frame(Vec<u8>),
    Sleep(Duration),
    /// Upgrade the connection to TLS (after the previous frames were written).
    StartTls,
    Close,
}
