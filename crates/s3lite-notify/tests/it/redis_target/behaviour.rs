use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{RedisArgs, RedisTarget};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

/// How the fake server answers.
#[derive(Default)]
pub(super) struct Behaviour {
    /// The answer to `TYPE <key>` (`none` when empty).
    pub(super) key_type: String,
    /// Answers `-NOAUTH` to everything but AUTH until this password was given.
    pub(super) password: Option<String>,
    /// Answers `-ERR boom` to `HSET`, `HDEL` and `RPUSH`.
    pub(super) refuse_writes: bool,
    /// Answers `-ERR busy` to `PING`.
    pub(super) refuse_ping: bool,
}
