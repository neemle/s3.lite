use crate::prelude::{Error, Result};
use s3lite_rt::block_on;
use std::sync::Arc;
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, NoTls};

pub(super) type Connection = Arc<dyn PostgresConnection>;
pub(super) type Dial = Arc<dyn Fn(&str) -> Result<Connection> + Send + Sync>;

pub(super) trait PostgresConnection: Send + Sync {
    fn is_closed(&self) -> bool;
    fn ping(&self) -> Result<()>;
    fn execute(&self, sql: &str, params: &[&(dyn ToSql + Sync)]) -> Result<()>;
}

pub(super) fn connect(conn_string: &str) -> Result<Connection> {
    // The connection task must be spawned inside the runtime used to dial.
    // The current PostgreSQL driver uses NoTls; libpq TLS options are not implemented.
    block_on(async {
        let (client, connection) = tokio_postgres::connect(conn_string, NoTls).await?;
        tokio::spawn(connection);
        Ok(Arc::new(client) as Connection)
    })
}

impl PostgresConnection for Client {
    fn is_closed(&self) -> bool {
        Client::is_closed(self)
    }

    fn ping(&self) -> Result<()> {
        block_on(self.simple_query("SELECT 1")).map(|_| ()).map_err(Error::from)
    }

    fn execute(&self, sql: &str, params: &[&(dyn ToSql + Sync)]) -> Result<()> {
        block_on(Client::execute(self, sql, params)).map(|_| ()).map_err(Error::from)
    }
}

#[cfg(all(test, feature = "postgres"))]
#[path = "psql_dial_tests.rs"]
mod dial_tests;
