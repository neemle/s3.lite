use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::ldap_server::fake::decode_result::serve;
use crate::ldap_server::fake::req::Req;
use crate::ldap_server::fake::handler::Handler;

/// The accept loop of a server: one thread per connection, every request logged.
pub(super) struct Acceptor {
    pub(super) listener: TcpListener,
    pub(super) tls: Option<Arc<rustls::ServerConfig>>,
    pub(super) handler: Arc<Mutex<Handler>>,
    pub(super) log: Arc<Mutex<Vec<Req>>>,
    pub(super) connections: Arc<Mutex<usize>>,
    pub(super) limit: Option<usize>,
}

impl Acceptor {
pub(super) fn run(self) {
        for connection in self.listener.incoming().flatten() {
            let accepted = {
                let mut count = self.connections.lock().unwrap();
                *count += 1;
                *count
            };
            let (handler, log, tls) = (self.handler.clone(), self.log.clone(), self.tls.clone());
            std::thread::spawn(move || serve(connection, tls, handler, log));
            if self.limit.is_some_and(|maximum| accepted >= maximum) {
                break; // dropping the listener refuses every later dial
            }
        }
    }
}
