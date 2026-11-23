use crate::common::{TempDir, clean, dead_addr, ev, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{PostgreSQLArgs, PostgreSQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use crate::pg_target::behaviour::Behaviour;
use crate::pg_target::error_format::serve;

pub(super) struct Postgres {
    pub(super) address: String,
    /// The text of every Parse and every simple query.
    pub(super) statements: Arc<Mutex<Vec<String>>>,
    /// The values of the parameters of every Bind.
    pub(super) parameters: Arc<Mutex<Vec<Vec<Vec<u8>>>>>,
    pub(super) behaviour: Arc<Mutex<Behaviour>>,
    pub(super) connections: Arc<Mutex<Vec<TcpStream>>>,
}

impl Postgres {
pub(super) fn start() -> Postgres {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let postgres = Postgres {
            address: listener.local_addr().unwrap().to_string(),
            statements: Arc::default(),
            parameters: Arc::default(),
            behaviour: Arc::default(),
            connections: Arc::default(),
        };
        let (statements, parameters, behaviour, connections) = (postgres.statements.clone(), postgres.parameters.clone(), postgres.behaviour.clone(), postgres.connections.clone());
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                connections.lock().push(connection.try_clone().unwrap());
                let (statements, parameters, behaviour) = (statements.clone(), parameters.clone(), behaviour.clone());
                std::thread::spawn(move || serve(connection, &statements, &parameters, &behaviour));
            }
        });
        postgres
    }

pub(super) fn hang_up(&self) {
        for connection in self.connections.lock().drain(..) {
            let _ = connection.shutdown(Shutdown::Both);
        }
    }

pub(super) fn count_of(&self, prefix: &str) -> usize {
        self.statements.lock().iter().filter(|statement| statement.starts_with(prefix)).count()
    }
}
