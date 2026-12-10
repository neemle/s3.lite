use anyhow::Result;
use std::sync::Arc;
use std::time::Duration;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::pki_types::ServerName;
use crate::pkg::ldapv3::constants_scope::{ERROR_NETWORK, LDAP_RESULT_CONNECT_ERROR};
use crate::pkg::ldapv3::error_fold::new_error;
use crate::pkg::ldapv3::{Conn, DialOpt};
use crate::pkg::ldapv3::conn_stream::{ConnStream, Socket, TCP_OPERATIONS};
use super::{default_tls_config, insecure_tls_config, split_url};

pub(super) fn dial_socket(host: &str, port: u16, timeout: Option<Duration>) -> Result<Socket> {
    dial_resolved_with((host, port).to_socket_addrs(), timeout, |addrs, timeout| {
        connect_any(addrs, timeout).map(|stream| Socket::new(stream, TCP_OPERATIONS))
    })
}

pub(crate) fn dial_resolved_with(
    addresses: std::io::Result<impl Iterator<Item = SocketAddr>>,
    timeout: Option<Duration>,
    connect: fn(&[SocketAddr], Option<Duration>) -> Result<Socket>,
) -> Result<Socket> {
    let resolved = addresses.map_err(|error| new_error(LDAP_RESULT_CONNECT_ERROR, error))?;
    let addresses: Vec<_> = resolved.collect();
    connect(&addresses, timeout)
}

// connectAny - the first address that accepts the connection; the last failure otherwise.
pub(crate) fn connect_any(addrs: &[SocketAddr], timeout: Option<Duration>) -> Result<TcpStream> {
    connect_any_with(
        addrs,
        timeout,
        |address, timeout| connect_tcp_with(address, timeout, TcpStream::connect, TcpStream::connect_timeout),
        TcpStream::set_nodelay,
    )
}

pub(crate) fn connect_tcp_with<S>(
    address: &SocketAddr,
    timeout: Option<Duration>,
    connect: fn(SocketAddr) -> std::io::Result<S>,
    connect_timeout: fn(&SocketAddr, Duration) -> std::io::Result<S>,
) -> std::io::Result<S> {
    match timeout {
        Some(duration) => connect_timeout(address, duration),
        None => connect(*address),
    }
}

pub(crate) fn connect_any_with<S>(
    addrs: &[SocketAddr],
    timeout: Option<Duration>,
    mut connect: impl FnMut(&SocketAddr, Option<Duration>) -> std::io::Result<S>,
    set_nodelay: impl Fn(&S, bool) -> std::io::Result<()>,
) -> Result<S> {
    let mut last = "no address resolved".to_string();
    for address in addrs {
        match connect(address, timeout) {
            Ok(stream) => {
                let _ = set_nodelay(&stream, true);
                return Ok(stream);
            }
            Err(error) => last = error.to_string(),
        }
    }
    Err(new_error(LDAP_RESULT_CONNECT_ERROR, last))
}

pub(crate) fn tls_wrap(tcp: Socket, host: &str, config: Arc<rustls::ClientConfig>) -> Result<ConnStream> {
    tls_wrap_with_timeout(tcp, host, config, None)
}

pub(crate) fn tls_server_name(host: &str) -> Result<ServerName<'static>> {
    ServerName::try_from(host.to_string()).map_err(|error| new_error(ERROR_NETWORK, format!("ldap: invalid TLS server name {:?}: {}", host, error)))
}

pub(super) fn tls_wrap_with_timeout(tcp: Socket, host: &str, config: Arc<rustls::ClientConfig>, timeout: Option<Duration>) -> Result<ConnStream> {
    let name = tls_server_name(host)?;
    let connection = rustls::ClientConnection::new(config, name).expect("a client configuration of this crate accepts a valid server name");
    let mut stream = rustls::StreamOwned::new(connection, tcp);
    handshake_with_timeout(
        &mut stream,
        timeout,
        |stream, timeout| {
            stream.sock.set_read_timeout(timeout)?;
            stream.sock.set_write_timeout(timeout)
        },
        |stream| {
            // Complete the handshake eagerly so certificate errors surface from Dial / StartTLS.
            while stream.conn.is_handshaking() {
                stream.conn.complete_io(&mut stream.sock).map_err(|error| new_error(ERROR_NETWORK, format!("ldap: TLS handshake failed: {}", error)))?;
            }
            Ok(())
        },
    )?;
    Ok(ConnStream::Tls(Box::new(stream)))
}

pub(crate) fn handshake_with_timeout<S>(
    stream: &mut S,
    timeout: Option<Duration>,
    set_timeout: impl Fn(&S, Option<Duration>) -> std::io::Result<()>,
    handshake: impl FnOnce(&mut S) -> Result<()>,
) -> Result<()> {
    if timeout.is_none() {
        return handshake(stream);
    }
    let connect_error = |error| new_error(LDAP_RESULT_CONNECT_ERROR, error);
    set_timeout(stream, timeout).map_err(connect_error)?;
    handshake(stream)?;
    // Request timeouts are configured separately after the connection is established.
    set_timeout(stream, None).map_err(connect_error)
}

pub(crate) fn dial_opts_with(
    address: &str,
    options: &[DialOpt],
    connect: impl FnOnce(&str, u16, Option<Duration>) -> Result<Socket>,
    load_default_tls: fn() -> Arc<rustls::ClientConfig>,
) -> Result<Conn> {
    let (scheme, host, port) = split_url(address)?;
    let mut settings = UrlDialSettings::default();
    for option in options {
        match option {
            DialOpt::TLSConfig(config) => settings.tls_config = Some(config.clone()),
            DialOpt::InsecureSkipVerify(skip) => settings.insecure = *skip,
            DialOpt::Timeout(duration) => settings.timeout = Some(*duration).filter(|value| !value.is_zero()),
        }
    }
    let socket = connect(&host, port, settings.timeout)?;
    finish_url_dial(host, socket, scheme == "ldaps", settings, load_default_tls)
}

#[derive(Default)]
pub(super) struct UrlDialSettings {
    timeout: Option<Duration>,
    insecure: bool,
    tls_config: Option<Arc<rustls::ClientConfig>>,
}

pub(super) fn finish_url_dial(
    host: String,
    socket: Socket,
    is_tls: bool,
    settings: UrlDialSettings,
    load_default_tls: fn() -> Arc<rustls::ClientConfig>,
) -> Result<Conn> {
    let stream = if is_tls {
        let config = if settings.insecure {
            insecure_tls_config()
        } else {
            settings.tls_config.unwrap_or_else(load_default_tls)
        };
        tls_wrap_with_timeout(socket, &host, config, settings.timeout)?
    } else {
        ConnStream::Plain(socket)
    };
    Ok(Conn {
        stream: Some(stream),
        msg_id: 0,
        host,
        insecure_skip_verify: settings.insecure,
        is_tls,
        timeout: Duration::ZERO,
    })
}

/// DialURL connects to the given ldap URL ("ldap://host:389", "ldaps://host:636").
pub fn dial_url(address: &str, options: Vec<DialOpt>) -> Result<Conn> {
    dial_opts_with(address, &options, dial_socket, default_tls_config)
}

/// Dial connects to the given address on the given network (plain TCP).
pub fn dial(network: &str, address: &str) -> Result<Conn> {
    dial_direct_with(network, address, None, dial_socket)
}

/// DialTLS connects to the given address using TLS.
pub fn dial_tls(network: &str, address: &str, config: Arc<rustls::ClientConfig>) -> Result<Conn> {
    dial_direct_with(network, address, Some(config), dial_socket)
}

pub(crate) fn dial_direct_with(
    network: &str,
    address: &str,
    config: Option<Arc<rustls::ClientConfig>>,
    connect: impl FnOnce(&str, u16, Option<Duration>) -> Result<Socket>,
) -> Result<Conn> {
    if !network.starts_with("tcp") {
        return Err(new_error(ERROR_NETWORK, format!("ldap: unsupported network {:?}", network)));
    }
    let default_port = if config.is_some() { 636 } else { 389 };
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port_text)) => {
            let host = host.trim_matches(|character| character == '[' || character == ']');
            let port = port_text.parse::<u16>().map_err(|error| new_error(ERROR_NETWORK, error))?;
            (host.to_string(), port)
        }
        None => (address.to_string(), default_port),
    };
    let tcp = connect(&host, port, None)?;
    let (stream, is_tls) = match config {
        Some(config) => (tls_wrap(tcp, &host, config)?, true),
        None => (ConnStream::Plain(tcp), false),
    };
    Ok(Conn {
        stream: Some(stream),
        msg_id: 0,
        host,
        insecure_skip_verify: false,
        is_tls,
        timeout: Duration::ZERO,
    })
}
