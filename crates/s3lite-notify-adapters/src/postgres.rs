//! PostgreSQL: the connection trait of the target and its `tokio-postgres` implementation.

use anyhow::{Error, Result};
use s3lite_rt::block_on;
use std::sync::Arc;
use tokio_postgres::tls::MakeTlsConnect;
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, Config, Socket};

pub type Connection = Arc<dyn PostgresConnection>;
pub type Dial = Arc<dyn Fn(&str) -> Result<Connection> + Send + Sync>;

pub trait PostgresConnection: Send + Sync {
    fn is_closed(&self) -> bool;
    fn ping(&self) -> Result<()>;
    fn execute(&self, sql: &str, params: &[&(dyn ToSql + Sync)]) -> Result<()>;
}

pub fn connect<T>(config: &Config, tls: T) -> Result<Connection>
where
    T: MakeTlsConnect<Socket>,
    T::Stream: Send + 'static,
{
    // The connection task must be spawned inside the runtime used to dial.
    block_on(async {
        let (client, connection) = config.connect(tls).await?;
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
