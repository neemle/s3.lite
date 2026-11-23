use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::EventFormat;
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::{EventFormat, json_bytes};
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_conn_err};
#[cfg(feature = "mysql")]
use mysql::prelude::Queryable;

// xnet "pkg/net"




// TODO(port): github.com/go-sql-driver/mysql + database/sql -> `mysql` crate (sync, pooled).
// sql.Stmt is represented by its SQL text (prepared lazily per execution).
pub(crate) type SqlStmt = String;
