//! PORT OF go-src/internal/http/check_port_linux.go (58 lines)
#![warn(unused_must_use)]
use crate::internal::http::dial_dnscache::net_join_host_port;
use crate::internal::http::dial_linux::syscall_setsockopt_string;
use crate::internal::http::listener::TCPOptions;
use anyhow::anyhow;
use crate::prelude::Result;
//go:build linux

use std::net::ToSocketAddrs;

// The first address a resolution gives (a name that resolves to nothing has none).
fn first_address(resolve: &dyn Fn() -> std::io::Result<Vec<std::net::SocketAddr>>) -> Result<std::net::SocketAddr> {
    resolve()?.into_iter().next().ok_or_else(|| anyhow!("no suitable address found"))
}

// When an interface is specified look for specifically port availability on the specified interface if any.
fn bind_to_interface(socket: socket2::Socket, interface: &str) -> socket2::Socket {
    if !interface.is_empty() {
        let _ = syscall_setsockopt_string(std::os::fd::AsRawFd::as_raw_fd(&socket), libc::SOL_SOCKET, libc::SO_BINDTODEVICE, interface);
    }
    socket
}

// CheckPortAvailability - check if given host and port is already in use.
// Note: The check method tries to listen on given port and closes it.
// It is possible to have a disconnected client in this tiny window of time.
pub fn check_port_availability(host: &str, port: &str, options: TCPOptions) -> Result<()> {
    // Go's net.Listen treats an empty host as the wildcard address; std's resolver rejects it.
    let address = net_join_host_port(if host.is_empty() { "0.0.0.0" } else { host }, port);
    let addr = first_address(&|| address.to_socket_addrs().map(Iterator::collect))?;
    // As we are able to listen on this network, the port is not in use: the socket is closed again on return.
    socket2::Socket::new(socket2::Domain::for_address(addr), socket2::Type::STREAM, Some(socket2::Protocol::TCP))
        .and_then(|socket| socket.set_reuse_address(true).map(|()| socket))
        .map(|socket| bind_to_interface(socket, &options.interface))
        .and_then(|socket| socket.bind(&addr.into()).map(|()| socket))
        .and_then(|socket| socket.listen(128))
        .map_err(Into::into)
}

#[cfg(test)]
mod tests;
