//! PORT OF go-src/internal/http/check_port_linux.go (58 lines)
#![warn(unused_must_use)]
use crate::internal::http::dial_dnscache::net_join_host_port;
use crate::internal::http::dial_linux::syscall_setsockopt_string;
use crate::internal::http::listener::{RawConn, TCPOptions, new_socket, raw_conn_of};
use base64::Engine as _;
use http_body_util::BodyExt as _;
use anyhow::anyhow;
use crate::prelude::Result;
//go:build linux

use std::net::ToSocketAddrs;

// CheckPortAvailability - check if given host and port is already in use.
// Note: The check method tries to listen on given port and closes it.
// It is possible to have a disconnected client in this tiny window of time.
pub fn check_port_availability(host: &str, port: &str, options: TCPOptions) -> Result<()> {
    // lc := &net.ListenConfig{ Control: func(network, address string, c syscall.RawConn) error {...} }
    let lc_control = |_network: &str, _address: &str, fd: RawConn| -> Result<()> {
        if options.interface != "" {
            // When interface is specified look for specifically port availability on
            // the specified interface if any.
            let _ = syscall_setsockopt_string(fd as i32, libc::SOL_SOCKET, libc::SO_BINDTODEVICE, &options.interface);
        }
        Ok(())
    };

    // ctx, cancel := context.WithTimeout(context.Background(), time.Second)
    // TODO(port): 1 second listen timeout (only matters for name resolution)

    // l, err := lc.Listen(ctx, "tcp", net.JoinHostPort(host, port))
    // Go's net.Listen treats an empty host as the wildcard address; std's resolver rejects it.
    let address = net_join_host_port(if host.is_empty() { "0.0.0.0" } else { host }, port);
    let addr = address
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| anyhow!("no suitable address found"))?;
    let sock = new_socket(addr)?;
    sock.set_reuseaddr(true)?;
    lc_control("tcp", &address, raw_conn_of(&sock))?;
    sock.bind(addr)?;
    let rc = unsafe { libc::listen(raw_conn_of(&sock) as i32, 128) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().into());
    }

    // As we are able to listen on this network, the port is not in use.
    // Close the listener and continue check other networks.
    // return l.Close()
    drop(sock);
    Ok(())
}
