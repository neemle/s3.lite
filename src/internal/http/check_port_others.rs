//! PORT OF go-src/internal/http/check_port_others.go (46 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
//go:build !linux

// CheckPortAvailability - check if given host and port is already in use.
// Note: The check method tries to listen on given port and closes it.
// It is possible to have a disconnected client in this tiny window of time.
#[cfg(not(target_os = "linux"))]
pub fn CheckPortAvailability(host: &str, port: &str, opts: TCPOptions) -> Result<()> {
    // lc := &net.ListenConfig{}

    // ctx, cancel := context.WithTimeout(context.Background(), time.Second)
    // TODO(port): 1 second listen timeout

    let l = std::net::TcpListener::bind(net_JoinHostPort(host, port))?;

    // As we are able to listen on this network, the port is not in use.
    // Close the listener and continue check other networks.
    drop(l);
    Ok(())
}
