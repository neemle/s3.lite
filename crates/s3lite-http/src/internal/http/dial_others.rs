//! PORT OF go-src/internal/http/dial_others.go (50 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
//go:build !linux

use futures::future::BoxFuture;
use futures::FutureExt;
use tokio_util::sync::CancellationToken;

// TODO: if possible implement for non-linux platforms, not a priority at the moment
//
//nolint:unused
#[cfg(not(target_os = "linux"))]
pub fn setTCPParametersFn(opts: TCPOptions) -> ControlFn {
    Arc::new(move |network: &str, address: &str, c: RawConn| -> Result<()> { Ok(()) })
}

// DialContext is a function to make custom Dial for internode communications
#[cfg(not(target_os = "linux"))]
pub type DialContext = Arc<dyn Fn(CancellationToken, String, String) -> BoxFuture<'static, Result<Conn>> + Send + Sync>;

// NewInternodeDialContext configures a custom dialer for internode communications
#[cfg(not(target_os = "linux"))]
pub fn NewInternodeDialContext(dialTimeout: Duration, _: TCPOptions) -> DialContext {
    Arc::new(move |ctx: CancellationToken, network: String, addr: String| {
        async move {
            let dialer = net_Dialer {
                Timeout: dialTimeout,
                KeepAlive: Duration::ZERO,
                Control: None,
            };
            dialer.DialContext(ctx, &network, &addr).await
        }
        .boxed()
    })
}
