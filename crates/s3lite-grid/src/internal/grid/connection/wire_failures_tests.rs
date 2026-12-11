//! What one connection does when its wire fails or stays silent: a send that is never taken, a connect message that cannot be
//! written, a write loop whose socket breaks (or whose writer panics), the queue of a connection that is being reset, the
//! answer to the acknowledgement of a mux that is gone, the first ping, and a sub-route stream asked for with a spent deadline.
//! The connection is the real one of a manager that is never dialled (the peer would dial it); the wire is a test double.
use super::constants::{STATE_CONNECTION_ERROR, STATE_UNCONNECTED};
use super::grid_log::{drain_out_queue, drop_one_queued, encode_frame};
use super::outgoing::Outgoing;
use super::{peer_went_away, unix_nano_now, ConnHandle, ConnWriterRef};
use crate::internal::grid::*;
use crate::transport_tests::support::server_side;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::AsyncWrite;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

mod wire_failures_writes;
mod wire_failures_lost_connection;
