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
use crate::internal::event::target::postgresql::psql_conn::validate_psql_table_name;

// PostgreSQLArgs - PostgreSQL target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct PostgreSQLArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "format")]
    pub format: String,
    #[serde(rename = "connectionString")]
    pub connection_string: String,
    #[serde(rename = "table")]
    pub table: String,
    #[serde(rename = "host")]
    pub host: xnet::Host, // default: localhost
    #[serde(rename = "port")]
    pub port: String, // default: 5432
    #[serde(rename = "username")]
    pub username: String, // default: user running s3.lite
    #[serde(rename = "password")]
    pub password: String, // default: no password
    #[serde(rename = "database")]
    pub database: String, // default: same as user
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
    #[serde(rename = "maxOpenConnections")]
    pub max_open_connections: i32,
}

impl PostgreSQLArgs {
// Validate PostgreSQLArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }
        if self.table == "" {
            return Err(anyhow!("empty table name"));
        }
        validate_psql_table_name(&self.table)?;

        EventFormat::parse(&self.format).map_err(|_| anyhow!("unrecognized format value"))?;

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

impl PostgreSQLArgs {
// Some fields need to be specified when ConnectionString is unspecified. No pq API helps to validate a
    // connection string prior to connecting, so there is no validation of it for now.
    fn validate_connection(&self) -> Result<()> {
        if self.connection_string != "" {
            return Ok(());
        }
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
