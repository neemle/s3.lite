use crate::internal::http::server::ConnState::*;
use crate::internal::http::listener::IdleHandle;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use s3lite_tlskit::TlsConnInfo;
use crate::internal::http::server::ConnState;
use crate::internal::http::server::serve_cfg::ServeCfg;
use crate::internal::http::server::req_guard::ReqGuard;

// activeTracker - turns request start / end on a connection into ConnState transitions.
pub(super) struct ActiveTracker {
    pub(super) n: std::sync::atomic::AtomicUsize,
    pub(super) serve: Arc<ServeCfg>,
    pub(super) idle: IdleHandle,
    pub(super) h2: bool,
    pub(super) tls: Option<TlsConnInfo>,
}

impl ActiveTracker {
// the `net.Conn` handed to ConnState: the deadline handle, except on HTTP/2 where only the TLS state is offered
    pub(super) fn notify(&self, state: ConnState) {
        match (&self.tls, self.h2) {
            (Some(tracker), true) => self.serve.state(tracker, state),
            _ => self.serve.state(&self.idle, state),
        }
    }

pub(super) fn begin(self: &Arc<Self>) -> ReqGuard {
        if self.n.fetch_add(1, Ordering::SeqCst) == 0 {
            self.notify(StateActive);
        }
        ReqGuard { tracker: self.clone() }
    }
}
