use crate::common::{TempDir, clean, dead_addr, ev, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{PostgreSQLArgs, PostgreSQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;

pub(super) const TIMESTAMPTZ: i32 = 1184;

pub(super) const TEXT: i32 = 25;

pub(super) const JSONB: i32 = 3802;
