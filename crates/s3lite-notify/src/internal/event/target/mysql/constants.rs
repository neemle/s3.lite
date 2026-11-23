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

// "%s" replaced with the table name.
pub(crate) const MYSQL_TABLE_EXISTS: &str = "SELECT 1 FROM %s;";

// Some MySQL has a 3072 byte limit on key sizes.
pub(crate) const MYSQL_CREATE_NAMESPACE_TABLE: &str = "CREATE TABLE %s (
             key_name VARCHAR(3072) NOT NULL,
             key_hash CHAR(64) GENERATED ALWAYS AS (SHA2(key_name, 256)) STORED NOT NULL PRIMARY KEY,
             value JSON)
           CHARACTER SET = utf8mb4 COLLATE = utf8mb4_bin ROW_FORMAT = Dynamic;";

pub(crate) const MYSQL_CREATE_ACCESS_TABLE: &str = "CREATE TABLE %s (event_time DATETIME NOT NULL, event_data JSON)
                                    ROW_FORMAT = Dynamic;";

pub(crate) const MYSQL_UPDATE_ROW: &str = "INSERT INTO %s (key_name, value) VALUES (?, ?) ON DUPLICATE KEY UPDATE value=VALUES(value);";

pub(crate) const MYSQL_DELETE_ROW: &str = "DELETE FROM %s WHERE key_hash = SHA2(?, 256);";

pub(crate) const MYSQL_INSERT_ROW: &str = "INSERT INTO %s (event_time, event_data) VALUES (?, ?);";

// MySQL related constants
pub(crate) const MY_SQL_FORMAT: &str = "format";

pub(crate) const MY_SQLDSN_STRING: &str = "dsn_string";

pub(crate) const MY_SQL_TABLE: &str = "table";

pub(crate) const MY_SQL_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const MY_SQL_QUEUE_DIR: &str = "queue_dir";

pub(crate) const MY_SQL_MAX_OPEN_CONNECTIONS: &str = "max_open_connections";

pub(crate) const ENV_MY_SQL_ENABLE: &str = "S3LITE_NOTIFY_MYSQL_ENABLE";

pub(crate) const ENV_MY_SQL_FORMAT: &str = "S3LITE_NOTIFY_MYSQL_FORMAT";

pub(crate) const ENV_MY_SQLDSN_STRING: &str = "S3LITE_NOTIFY_MYSQL_DSN_STRING";

pub(crate) const ENV_MY_SQL_TABLE: &str = "S3LITE_NOTIFY_MYSQL_TABLE";

pub(crate) const ENV_MY_SQL_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_MYSQL_QUEUE_LIMIT";

pub(crate) const ENV_MY_SQL_QUEUE_DIR: &str = "S3LITE_NOTIFY_MYSQL_QUEUE_DIR";

pub(crate) const ENV_MY_SQL_MAX_OPEN_CONNECTIONS: &str = "S3LITE_NOTIFY_MYSQL_MAX_OPEN_CONNECTIONS";
