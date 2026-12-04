//! Redis: the synchronous server connection of the target, over the `redis` client.

use anyhow::Result;

/// A connection of the pool: any command channel of the client.
pub type RedisConn = Box<dyn ::redis::ConnectionLike + Send>;

/// Opens a connection to the server at `address` (`host:port`).
pub fn connect(address: &str) -> Result<RedisConn> {
    let client = ::redis::Client::open(format!("redis://{address}"))?;
    Ok(Box::new(client.get_connection()?))
}
