use crate::pkg::net as xnet;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::{EventFormat, deliver_stored, log_unless_offline, not_connected_if_conn_err};
use std::path::Path;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::mqtt::STORE_PREFIX;

// xnet "pkg/net"



// TODO(port): database/sql + github.com/lib/pq -> `tokio-postgres` crate (single connection, NoTls).
// sql.Stmt is represented by its SQL text (prepared per execution).
// Cargo features needed: tokio-postgres = { features = ["with-chrono-0_4", "with-serde_json-1"] }
pub(crate) type PsqlStmt = String;
