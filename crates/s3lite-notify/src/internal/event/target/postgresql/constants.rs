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

// "%s" replaced with the table name.
pub(crate) const PSQL_TABLE_EXISTS: &str = "SELECT 1 FROM %s;";

pub(crate) const PSQL_CREATE_NAMESPACE_TABLE: &str = "CREATE TABLE %s (key VARCHAR PRIMARY KEY, value JSONB);";

pub(crate) const PSQL_CREATE_ACCESS_TABLE: &str = "CREATE TABLE %s (event_time TIMESTAMP WITH TIME ZONE NOT NULL, event_data JSONB);";

pub(crate) const PSQL_UPDATE_ROW: &str = "INSERT INTO %s (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value;";

pub(crate) const PSQL_DELETE_ROW: &str = "DELETE FROM %s WHERE key = $1;";

pub(crate) const PSQL_INSERT_ROW: &str = "INSERT INTO %s (event_time, event_data) VALUES ($1, $2);";

// Postgres constants
pub(crate) const POSTGRES_FORMAT: &str = "format";

pub(crate) const POSTGRES_CONNECTION_STRING: &str = "connection_string";

pub(crate) const POSTGRES_TABLE: &str = "table";

pub(crate) const POSTGRES_QUEUE_DIR: &str = "queue_dir";

pub(crate) const POSTGRES_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const POSTGRES_MAX_OPEN_CONNECTIONS: &str = "max_open_connections";

pub(crate) const ENV_POSTGRES_ENABLE: &str = "S3LITE_NOTIFY_POSTGRES_ENABLE";

pub(crate) const ENV_POSTGRES_FORMAT: &str = "S3LITE_NOTIFY_POSTGRES_FORMAT";

pub(crate) const ENV_POSTGRES_CONNECTION_STRING: &str = "S3LITE_NOTIFY_POSTGRES_CONNECTION_STRING";

pub(crate) const ENV_POSTGRES_TABLE: &str = "S3LITE_NOTIFY_POSTGRES_TABLE";

pub(crate) const ENV_POSTGRES_QUEUE_DIR: &str = "S3LITE_NOTIFY_POSTGRES_QUEUE_DIR";

pub(crate) const ENV_POSTGRES_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_POSTGRES_QUEUE_LIMIT";

pub(crate) const ENV_POSTGRES_MAX_OPEN_CONNECTIONS: &str = "S3LITE_NOTIFY_POSTGRES_MAX_OPEN_CONNECTIONS";
