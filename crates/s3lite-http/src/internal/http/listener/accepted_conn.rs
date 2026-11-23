use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::listener::IdleHandle;

// AcceptedConn - an accepted connection with what net.Conn would answer: RemoteAddr / LocalAddr and the
// deadline handle that ConnState callbacks adjust.
pub struct AcceptedConn {
    pub conn: Conn,
    pub remote: Option<std::net::SocketAddr>,
    pub local: Option<std::net::SocketAddr>,
    pub idle: IdleHandle,
}
