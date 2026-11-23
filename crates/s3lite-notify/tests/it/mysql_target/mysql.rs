use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{MySQLArgs, MySQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use crate::mysql_target::behaviour::Behaviour;
use crate::mysql_target::packet_answer::serve;

pub(super) struct Mysql {
    pub(super) address: String,
    /// The text of every prepared statement and every query.
    pub(super) statements: Arc<Mutex<Vec<String>>>,
    /// The string parameters of every execution.
    pub(super) parameters: Arc<Mutex<Vec<Vec<Vec<u8>>>>>,
    /// The user name of every login.
    pub(super) users: Arc<Mutex<Vec<String>>>,
    pub(super) behaviour: Arc<Mutex<Behaviour>>,
    pub(super) connections: Arc<Mutex<Vec<TcpStream>>>,
}

impl Mysql {
pub(super) fn start() -> Mysql {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mysql = Mysql {
            address: listener.local_addr().unwrap().to_string(),
            statements: Arc::default(),
            parameters: Arc::default(),
            users: Arc::default(),
            behaviour: Arc::default(),
            connections: Arc::default(),
        };
        let shared = (mysql.statements.clone(), mysql.parameters.clone(), mysql.users.clone(), mysql.behaviour.clone(), mysql.connections.clone());
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                shared.4.lock().push(connection.try_clone().unwrap());
                let (statements, parameters, users, behaviour) = (shared.0.clone(), shared.1.clone(), shared.2.clone(), shared.3.clone());
                std::thread::spawn(move || serve(connection, &statements, &parameters, &users, &behaviour));
            }
        });
        mysql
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
