
// tlsClientSessionCacheSize is the cache size for client sessions.
pub(crate) static TLS_CLIENT_SESSION_CACHE_SIZE: usize = 100;

// WriteBufferSize 64KiB moving up from 4KiB default
pub const WRITE_BUFFER_SIZE: usize = 64 << 10;

// ReadBufferSize 64KiB moving up from 4KiB default
pub const READ_BUFFER_SIZE: usize = 64 << 10;
