use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{AMQPArgs, AMQPTarget};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use crate::amqp_target::published::Published;
use crate::amqp_target::behaviour::Behaviour;
use crate::amqp_target::an_error::serve;

pub(super) struct Broker {
    pub(super) address: String,
    pub(super) published: Arc<Mutex<Vec<Published>>>,
    /// The PLAIN response and the vhost of every connection.
    pub(super) logins: Arc<Mutex<Vec<(Vec<u8>, String)>>>,
    pub(super) exchanges: Arc<Mutex<Vec<(String, String)>>>,
    pub(super) behaviour: Arc<Mutex<Behaviour>>,
    /// Every connection that was accepted.
    pub(super) connections: Arc<Mutex<Vec<TcpStream>>>,
}

impl Broker {
pub(super) fn start() -> Broker {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let broker = Broker { address: listener.local_addr().unwrap().to_string(), published: Arc::default(), logins: Arc::default(), exchanges: Arc::default(), behaviour: Arc::default(), connections: Arc::default() };
        let (published, logins, exchanges, behaviour) = (broker.published.clone(), broker.logins.clone(), broker.exchanges.clone(), broker.behaviour.clone());
        let connections = broker.connections.clone();
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                connections.lock().push(connection.try_clone().unwrap());
                let (published, logins, exchanges, behaviour) = (published.clone(), logins.clone(), exchanges.clone(), behaviour.clone());
                std::thread::spawn(move || serve(connection, &published, &logins, &exchanges, &behaviour));
            }
        });
        broker
    }

/// Drops every connection that is open.
    pub(super) fn hang_up(&self) {
        for connection in self.connections.lock().drain(..) {
            let _ = connection.shutdown(std::net::Shutdown::Both);
        }
    }
}
