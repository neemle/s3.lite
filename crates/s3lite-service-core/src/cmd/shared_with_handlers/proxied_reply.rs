
/// A reply of another node, as the proxy collected it.
pub struct ProxiedReply {
    pub status: i32,
    pub headers: ::http::HeaderMap,
    pub body: Vec<u8>,
}
