use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::pki_types::{CertificateDer, ServerName};
use crate::pkg::go_ldap::constants_scope::{ERROR_NETWORK, LDAP_RESULT_CONNECT_ERROR};
use crate::pkg::go_ldap::error_fold::{decode_ber_value, hex_byte, new_error, trim_dn_padding};
use crate::pkg::go_ldap::AttributeTypeAndValue;
use crate::pkg::go_ldap::RelativeDN;
use crate::pkg::go_ldap::DN;
use crate::pkg::go_ldap::dn_parser::DnParser;
use crate::pkg::go_ldap::DialOpt;
use crate::pkg::go_ldap::Conn;
use crate::pkg::go_ldap::conn_stream::{ConnStream, Socket, TCP_OPERATIONS};
use crate::pkg::go_ldap::no_verify::NoVerify;

// pushUnescapedChar - a character that is not an escape character goes to the builder as is (a few must be escaped).
fn push_unescaped_char(character: char, builder: &mut Vec<u8>) -> Result<()> {
    match character {
        '"' | ';' | '<' | '>' => return Err(anyhow!("got unescaped character: '{}'", character)),
        '\0' => return Err(anyhow!("got unescaped NULL character")),
        _ => {}
    }
    let mut buffer = [0u8; 4];
    builder.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
    Ok(())
}

// decodeEscape - the escape sequence at s[i] (a backslash) goes to the builder, returns the number of runes it took.
fn decode_escape(characters: &[char], i: usize, builder: &mut Vec<u8>) -> Result<usize> {
    // If the escape character is the last character, it's a corrupted escaped character
    if i + 1 >= characters.len() {
        let all: String = characters.iter().collect();
        return Err(anyhow!("got corrupted escaped character: '{}'", all));
    }
    // If the escaped character is a special character, just add it to the builder and continue
    if matches!(characters[i + 1], ' ' | '"' | '#' | '+' | ',' | ';' | '<' | '=' | '>' | '\\') {
        let mut buffer = [0u8; 4];
        builder.extend_from_slice(characters[i + 1].encode_utf8(&mut buffer).as_bytes());
        return Ok(2);
    }
    // Otherwise it should be a hex-encoded character of the form \XX
    if i + 2 >= characters.len() {
        return Err(anyhow!("failed to decode escaped character: encoding/hex: invalid byte: {}", characters[i + 1]));
    }
    let xx: String = characters[i + 1..i + 3].iter().collect();
    let xx = xx.as_bytes();
    if xx.len() != 2 {
        return Err(anyhow!("failed to decode escaped character: invalid byte: {}", String::from_utf8_lossy(xx)));
    }
    builder.push(hex_byte(xx[0], xx[1]).map_err(|error| anyhow!("failed to decode escaped character: {}", error))?);
    Ok(3)
}

// decodeString: remove leading and trailing spaces and unescape (go-ldap v3.4.15).
pub(super) fn decode_string(str_: &str) -> Result<String> {
    let characters: Vec<char> = trim_dn_padding(str_, |character| character == ' ').chars().collect();
    let mut builder: Vec<u8> = Vec::new();
    let mut i = 0usize;
    while i < characters.len() {
        if characters[i] == '\\' {
            i += decode_escape(&characters, i, &mut builder)?;
        } else {
            push_unescaped_char(characters[i], &mut builder)?;
            i += 1;
        }
    }
    Ok(String::from_utf8_lossy(&builder).into_owned())
}

pub(super) fn set_value(text: &str) -> Result<String> {
    if text.len() > 0 && text.as_bytes()[0] == b'#' {
        decode_ber_value(&text[1..])
    } else {
        decode_string(text)
    }
}

/// ParseDN returns a distinguishedName or an error (go-ldap v3.4.15, RFC 4514).
pub fn parse_dn(str_: &str) -> Result<DN> {
    if str_.trim_matches(|character: char| character.is_whitespace()).is_empty() {
        return Ok(DN::default());
    }
    let mut parser = DnParser {
        src: str_,
        dn: DN::default(),
        rdn: RelativeDN::default(),
        attr: AttributeTypeAndValue::default(),
        escaping: false,
        start_pos: 0,
    };
    for (i, &byte) in str_.as_bytes().iter().enumerate() {
        parser.feed(i, byte)?;
    }
    parser.finish()
}

/// The client configuration builder over the aws-lc provider; that provider supports the safe default protocol versions.
fn tls_builder() -> rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().expect("the aws-lc-rs provider supports the safe default protocol versions")
}

pub(crate) fn insecure_tls_config() -> Arc<rustls::ClientConfig> {
    let verifier = NoVerify(rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms);
    Arc::new(tls_builder().dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth())
}

fn default_tls_config() -> Arc<rustls::ClientConfig> {
    // system trust store (Go: nil tls.Config.RootCAs)
    tls_config_from_certificates(rustls_native_certs::load_native_certs().certs)
}

pub(super) fn tls_config_from_certificates(certs: Vec<CertificateDer<'static>>) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(certs);
    tls_config_with_roots(roots)
}

/// The client configuration that trusts `roots` and sends no client certificate.
pub(crate) fn tls_config_with_roots(roots: rustls::RootCertStore) -> Arc<rustls::ClientConfig> {
    Arc::new(tls_builder().with_root_certificates(roots).with_no_client_auth())
}

// splitURL - "scheme://host[:port]" -> (scheme, host, port).  IPv6 hosts are written "[::1]".
pub(crate) fn split_url(address: &str) -> Result<(String, String, u16)> {
    let (scheme, rest) = match address.split_once("://") {
        Some((scheme, remainder)) => (scheme.to_ascii_lowercase(), remainder),
        None => return Err(new_error(ERROR_NETWORK, format!("ldap: invalid URL {:?}: missing scheme", address))),
    };
    let rest = rest.trim_end_matches('/');
    let def_port = match scheme.as_str() {
        "ldap" => 389,
        "ldaps" => 636,
        "ldapi" => return Err(new_error(ERROR_NETWORK, "ldap: ldapi:// (unix socket) is not supported")),
        _ => return Err(new_error(ERROR_NETWORK, format!("ldap: unsupported URL scheme {:?}", scheme))),
    };
    let (host, port_text) = if let Some(inner) = rest.strip_prefix('[') {
        // [v6]:port
        let (host, suffix) = inner.split_once(']').ok_or_else(|| new_error(ERROR_NETWORK, format!("ldap: invalid URL {:?}", address)))?;
        let port_text = if suffix.is_empty() {
            None
        } else {
            Some(suffix.strip_prefix(':').ok_or_else(|| new_error(ERROR_NETWORK, format!("ldap: invalid URL {:?}", address)))?)
        };
        (host, port_text)
    } else {
        match rest.rsplit_once(':') {
            Some((host, port_text)) => (host, Some(port_text)),
            None => (rest, None),
        }
    };
    let port = port_text.map(str::parse::<u16>).transpose().map_err(|_| new_error(ERROR_NETWORK, format!("ldap: invalid port in URL {:?}", address)))?;
    if host.is_empty() {
        return Err(new_error(ERROR_NETWORK, format!("ldap: invalid URL {:?}: empty host", address)));
    }
    Ok((scheme, host.to_string(), port.unwrap_or(def_port)))
}

fn dial_socket(host: &str, port: u16, timeout: Option<Duration>) -> Result<Socket> {
    dial_resolved_with((host, port).to_socket_addrs(), timeout, |addrs, timeout| {
        connect_any(addrs, timeout).map(|stream| Socket::new(stream, TCP_OPERATIONS))
    })
}

pub(super) fn dial_resolved_with(
    addresses: std::io::Result<impl Iterator<Item = SocketAddr>>,
    timeout: Option<Duration>,
    connect: fn(&[SocketAddr], Option<Duration>) -> Result<Socket>,
) -> Result<Socket> {
    let resolved = addresses.map_err(|error| new_error(LDAP_RESULT_CONNECT_ERROR, error))?;
    let addresses: Vec<_> = resolved.collect();
    connect(&addresses, timeout)
}

// connectAny - the first address that accepts the connection; the last failure otherwise.
pub(super) fn connect_any(addrs: &[SocketAddr], timeout: Option<Duration>) -> Result<TcpStream> {
    connect_any_with(
        addrs,
        timeout,
        |address, timeout| connect_tcp_with(address, timeout, TcpStream::connect, TcpStream::connect_timeout),
        TcpStream::set_nodelay,
    )
}

pub(super) fn connect_tcp_with<S>(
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

pub(super) fn connect_any_with<S>(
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

pub(super) fn tls_wrap(tcp: Socket, host: &str, config: Arc<rustls::ClientConfig>) -> Result<ConnStream> {
    tls_wrap_with_timeout(tcp, host, config, None)
}

pub(super) fn tls_server_name(host: &str) -> Result<ServerName<'static>> {
    ServerName::try_from(host.to_string()).map_err(|error| new_error(ERROR_NETWORK, format!("ldap: invalid TLS server name {:?}: {}", host, error)))
}

fn tls_wrap_with_timeout(tcp: Socket, host: &str, config: Arc<rustls::ClientConfig>, timeout: Option<Duration>) -> Result<ConnStream> {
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

pub(super) fn handshake_with_timeout<S>(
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

pub(super) fn dial_opts_with(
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
struct UrlDialSettings {
    timeout: Option<Duration>,
    insecure: bool,
    tls_config: Option<Arc<rustls::ClientConfig>>,
}

fn finish_url_dial(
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

pub(super) fn dial_direct_with(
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
