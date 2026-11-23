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
#[cfg(feature = "mysql")]
use crate::internal::event::target::mysql::mysql_dsn::mysql_parse_dsn;

// MySQLArgs - MySQL target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct MySQLArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "format")]
    pub format: String,
    #[serde(rename = "dsnString")]
    pub dsn: String,
    #[serde(rename = "table")]
    pub table: String,
    #[serde(rename = "host")]
    pub host: xnet::URL,
    #[serde(rename = "port")]
    pub port: String,
    #[serde(rename = "user")]
    pub user: String,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "database")]
    pub database: String,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
    #[serde(rename = "maxOpenConnections")]
    pub max_open_connections: i32,
}

impl MySQLArgs {
// Validate MySQLArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }

        EventFormat::parse(&self.format)?;

        if self.table == "" {
            return Err(anyhow!("table unspecified"));
        }

        self.validate_connection()?;

        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }

        if self.max_open_connections < 0 {
            return Err(anyhow!("maxOpenConnections cannot be less than zero"));
        }

        Ok(())
    }
}

impl MySQLArgs {
// The DSN, or the fields that make up a connection when there is none, must be valid.
    fn validate_connection(&self) -> Result<()> {
        if self.dsn != "" {
            #[cfg(feature = "mysql")]
            mysql_parse_dsn(&self.dsn)?;
            #[cfg(not(feature = "mysql"))]
            if !self.dsn.contains('/') {
                return Err(anyhow!("invalid DSN: missing the slash separating the database name"));
            }
            return Ok(());
        }
        // Some fields need to be specified when DSN is unspecified
        if self.port == "" {
            return Err(anyhow!("unspecified port"));
        }
        if self.port.parse::<i64>().is_err() {
            return Err(anyhow!("invalid port"));
        }
        if self.database == "" {
            return Err(anyhow!("database unspecified"));
        }
        Ok(())
    }
}
