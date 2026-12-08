use std::sync::Arc;
use std::time::Duration;

// ------------------------------------------------------------------------------------------------
// Connection (network client: stubbed)
// ------------------------------------------------------------------------------------------------

/// DialOpt - options for Dial*.
#[derive(Clone)]
pub enum DialOpt {
    /// TLS client configuration (for ldaps:// and StartTLS)
    TLSConfig(Arc<rustls::ClientConfig>),
    /// Skip server certificate verification
    InsecureSkipVerify(bool),
    /// Connect timeout. Zero disables the timeout.
    Timeout(Duration),
}
