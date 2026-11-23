use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{RedisArgs, RedisTarget};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use crate::redis_target::behaviour::Behaviour;
use crate::redis_target::target_an::serve;

pub(super) struct Redis {
    pub(super) address: String,
    /// Every command, in arrival order, as its words.
    pub(super) commands: Arc<Mutex<Vec<Vec<String>>>>,
    pub(super) behaviour: Arc<Mutex<Behaviour>>,
}

impl Redis {
pub(super) fn start() -> Redis {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let redis = Redis { address: listener.local_addr().unwrap().to_string(), commands: Arc::default(), behaviour: Arc::default() };
        let (commands, behaviour) = (redis.commands.clone(), redis.behaviour.clone());
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                let (commands, behaviour) = (commands.clone(), behaviour.clone());
                std::thread::spawn(move || serve(connection, &commands, &behaviour));
            }
        });
        redis
    }

/// How many connections were opened (every dial names its client).
    pub(super) fn connections(&self) -> usize {
        self.words_of("CLIENT").iter().filter(|words| words[1].eq_ignore_ascii_case("SETNAME")).count()
    }

pub(super) fn words_of(&self, command: &str) -> Vec<Vec<String>> {
        self.commands.lock().iter().filter(|words| words[0].eq_ignore_ascii_case(command)).cloned().collect()
    }
}
