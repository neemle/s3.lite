use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::ldap_server::fake::constants::START_TLS_OID;
use crate::ldap_server::fake::decode_result::result;
use crate::ldap_server::fake::op::Op;
use crate::ldap_server::fake::req::Req;
use crate::ldap_server::fake::out::Out;
use crate::ldap_server::fake::dir::Dir;
use crate::ldap_server::fake::handler::Handler;
use crate::ldap_server::fake::acceptor::Acceptor;

pub struct Server {
    pub port: u16,
    log: Arc<Mutex<Vec<Req>>>,
    pub connections: Arc<Mutex<usize>>,
}

impl Server {
/// A plain server (StartTLS is possible when the handler answers with `Out::StartTls`).
    pub fn plain(handler: impl FnMut(&Req) -> Vec<Out> + Send + 'static) -> Server {
        Server::spawn(None, Box::new(handler), None)
    }

/// A server that speaks TLS from the first byte (ldaps://).
    pub(crate) fn ldaps(handler: impl FnMut(&Req) -> Vec<Out> + Send + 'static) -> Server {
        Server::spawn(Some(super::super::tls::server_config()), Box::new(handler), None)
    }

/// A plain server in front of a directory (Bind / Search answered from `dir`).
    pub fn dir(directory: Dir) -> Server {
        Server::plain(move |request| directory.handle(request))
    }

/// A server that upgrades to TLS on the StartTLS request and then serves `dir`.
    pub fn dir_starttls(directory: Dir) -> Server {
        Server::plain(move |request| match &request.op {
            Op::Extended { oid } if oid == START_TLS_OID => vec![result(request.id, 0x78, 0, ""), Out::StartTls],
            _ => directory.handle(request),
        })
    }

/// Like `dir`, but the listener is closed after `n` connections: later dials are refused.
    pub fn dir_limited(directory: Dir, connection_limit: usize) -> Server {
        Server::spawn(None, Box::new(move |request| directory.handle(request)), Some(connection_limit))
    }

/// An ldaps server that only speaks TLS 1.2.
    pub fn dir_ldaps_tls12(directory: Dir) -> Server {
        Server::spawn(Some(super::super::tls::server_config_tls12()), Box::new(move |request| directory.handle(request)), None)
    }

pub fn dir_ldaps(directory: Dir) -> Server {
        Server::ldaps(move |request| directory.handle(request))
    }

/// A directory server on a fixed port; None when the port cannot be bound (privileged or taken).
    pub fn dir_on(port: u16, directory: Dir) -> Option<Server> {
        let listener = TcpListener::bind(("127.0.0.1", port)).ok()?;
        Some(Server::spawn_on(listener, None, Box::new(move |request| directory.handle(request)), None))
    }

pub(super) fn spawn(tls: Option<Arc<rustls::ServerConfig>>, handler: Handler, limit: Option<usize>) -> Server {
        Server::spawn_on(TcpListener::bind("127.0.0.1:0").unwrap(), tls, handler, limit)
    }

fn spawn_on(listener: TcpListener, tls: Option<Arc<rustls::ServerConfig>>, handler: Handler, limit: Option<usize>) -> Server {
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(Mutex::new(0usize));
        let acceptor = Acceptor { listener, tls, handler: Arc::new(Mutex::new(handler)), log: log.clone(), connections: connections.clone(), limit };
        std::thread::spawn(move || acceptor.run());
        Server { port, log, connections }
    }

pub fn addr(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

pub fn url(&self) -> String {
        format!("ldap://127.0.0.1:{}", self.port)
    }

pub fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }

pub fn searches(&self) -> Vec<Op> {
        self.requests().into_iter().map(|request| request.op).filter(|operation| matches!(operation, Op::Search { .. })).collect()
    }

pub fn binds(&self) -> Vec<(String, String)> {
        self.requests()
            .into_iter()
            .filter_map(|request| match request.op {
                Op::Bind { dn, pw } => Some((dn, pw)),
                _ => None,
            })
            .collect()
    }
}
