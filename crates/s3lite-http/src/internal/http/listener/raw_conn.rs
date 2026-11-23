
// ---- stand-ins for Go's syscall.RawConn / net.ListenConfig ----

// RawConn - stand-in for syscall.RawConn: the raw socket descriptor (the fd).
pub(crate) type RawConn = i64;
