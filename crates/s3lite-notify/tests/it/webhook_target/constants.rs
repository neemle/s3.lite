use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{Server, TempDir, clean, dead_addr, ev, is_not_connected, server, wait_for};
use s3lite_bucket_rules::internal::event::{Event, STORE_EXTENSION, TargetID};
use s3lite_logger::internal::store;
use s3lite_logger::internal::store::Store;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{WebhookArgs, WebhookTarget};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub(super) const CLIENT_CERTIFICATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt");

pub(super) const CLIENT_KEY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key");

pub(super) const CERTIFICATE_AUTHORITY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem");
