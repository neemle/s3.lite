use crate::common::{TempDir, clean, dead_addr, ev, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{PostgreSQLArgs, PostgreSQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Behaviour {
    /// `SELECT 1 FROM <table>` fails with "undefined table" until a CREATE TABLE ran.
    pub(super) table_missing: bool,
    /// Every statement that is not a ping or a CREATE answers with this error text.
    pub(super) statement_error: Option<String>,
    /// The password the server asks for in clear text.
    pub(super) password: Option<String>,
    /// The ping `SELECT 1` is answered with an error.
    pub(super) ping_error: bool,
}
