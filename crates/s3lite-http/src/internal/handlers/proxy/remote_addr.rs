
// ---- Rust-side request accessors (the reference's *http.Request fields) ----
// TODO(port): the server layer must insert RemoteAddr / TlsInfo into request extensions.
#[derive(Clone, Debug, Default)]
pub struct RemoteAddr(pub String);
