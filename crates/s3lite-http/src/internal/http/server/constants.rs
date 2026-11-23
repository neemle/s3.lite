use std::time::Duration;

// DefaultIdleTimeout for idle inactive connections
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

// DefaultReadHeaderTimeout for very slow inactive connections
pub const DEFAULT_READ_HEADER_TIMEOUT: Duration = Duration::from_secs(30);

// DefaultMaxHeaderBytes - default maximum HTTP header size in bytes.
pub const DEFAULT_MAX_HEADER_BYTES: usize = 1 * 1024 * 1024;

// The preface a client opens an HTTP/2 connection with (RFC 9113 3.4).
pub(super) const H2_PREFACE: &[u8; 24] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
