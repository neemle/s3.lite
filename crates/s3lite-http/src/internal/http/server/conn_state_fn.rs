use std::sync::Arc;
use crate::internal::http::server::ConnState;

// ConnStateFn - func(conn net.Conn, state http.ConnState); conn is passed as `&dyn Any`
// so that callers can type-switch (e.g. *deadlineconn.DeadlineConn, *tls.Conn).
pub(crate) type ConnStateFn = Arc<dyn Fn(&dyn std::any::Any, ConnState) + Send + Sync>;
