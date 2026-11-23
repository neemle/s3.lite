use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{MySQLArgs, MySQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Behaviour {
    /// `SELECT 1 FROM <table>` fails with "table does not exist" until a CREATE TABLE ran.
    pub(super) table_missing: bool,
    /// Executing an INSERT or DELETE fails with this text.
    pub(super) statement_error: Option<String>,
    /// The login is refused.
    pub(super) refuse_login: bool,
}
