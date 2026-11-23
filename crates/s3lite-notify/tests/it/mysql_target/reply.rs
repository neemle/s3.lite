use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{MySQLArgs, MySQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;

/// What the fake server does after one command packet.
pub(super) enum Reply {
    Quit,
    Skip,
    Send(Vec<u8>),
}
