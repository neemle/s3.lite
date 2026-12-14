use s3lite_notify_adapters::nats::Connection;
use super::super::new_nats_target;
use super::{NATSArgs, NATSTarget, nats_block};
use crate::internal::{event, store};
use crate::pkg::net::parse_host;
use async_nats::client::{PublishError, PublishErrorKind};
use async_nats::jetstream::context::{PublishError as StreamError, PublishErrorKind as StreamErrorKind};
use async_nats::{ConnectError, ConnectErrorKind};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[path = "nats_target_tests/broker.rs"]
mod broker;

use broker::{Broker, Delivery};

#[path = "nats_target_tests/nats_target_connect.rs"]
mod nats_target_connect;
#[path = "nats_target_tests/nats_target_close.rs"]
mod nats_target_close;
#[path = "nats_target_tests/nats_target_replay.rs"]
mod nats_target_replay;
use nats_target_close::{nats_test_credentials};
use nats_target_replay::{ScratchDir, args, assert_not_connected, connected_target, created_event, jetstream_args, silent_logger};
