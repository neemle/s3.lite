use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::http::listener::RawConn;

// ControlFn - stand-in for net.ListenConfig.Control / net.Dialer.Control
// func(network, address string, c syscall.RawConn) error
pub(crate) type ControlFn = Arc<dyn Fn(&str, &str, RawConn) -> Result<()> + Send + Sync>;
