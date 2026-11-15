//! PORT OF go-src/internal/http/check_port_linux.go (58 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
//go:build linux

use std::net::ToSocketAddrs;

// CheckPortAvailability - check if given host and port is already in use.
// Note: The check method tries to listen on given port and closes it.
// It is possible to have a disconnected client in this tiny window of time.
#[cfg(target_os = "linux")]
pub fn CheckPortAvailability(host: &str, port: &str, opts: TCPOptions) -> Result<()> {
    // lc := &net.ListenConfig{ Control: func(network, address string, c syscall.RawConn) error {...} }
    let lc_Control = |network: &str, address: &str, fd: RawConn| -> Result<()> {
        if opts.Interface != "" {
            // When interface is specified look for specifically port availability on
            // the specified interface if any.
            let _ = syscall_SetsockoptString(fd as i32, libc::SOL_SOCKET, libc::SO_BINDTODEVICE, &opts.Interface);
        }
        Ok(())
    };

    // ctx, cancel := context.WithTimeout(context.Background(), time.Second)
    // TODO(port): 1 second listen timeout (only matters for name resolution)

    // l, err := lc.Listen(ctx, "tcp", net.JoinHostPort(host, port))
    // Go's net.Listen treats an empty host as the wildcard address; std's resolver rejects it.
    let address = net_JoinHostPort(if host.is_empty() { "0.0.0.0" } else { host }, port);
    let addr = address
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| anyhow!("no suitable address found"))?;
    let sock = if addr.is_ipv4() { tokio::net::TcpSocket::new_v4()? } else { tokio::net::TcpSocket::new_v6()? };
    sock.set_reuseaddr(true)?;
    lc_Control("tcp", &address, raw_conn_of(&sock))?;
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
