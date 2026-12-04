//! MySQL: the connection trait of the target and its `mysql` pool implementation.

use anyhow::{Error, Result};
use mysql::prelude::Queryable;
use mysql::{Opts, Params, Pool};
use std::sync::Arc;

pub type Connection = Arc<dyn MySqlConnection>;
pub type Dial = Arc<dyn Fn(Opts) -> Result<Connection> + Send + Sync>;

pub trait MySqlConnection: Send + Sync {
    fn ping(&self) -> Result<()>;
    fn execute(&self, sql: &str, params: Params) -> Result<()>;
}

pub fn connect(options: Opts) -> Result<Connection> {
    Ok(Arc::new(Pool::new(options)?))
}

impl MySqlConnection for Pool {
    fn ping(&self) -> Result<()> {
        self.get_conn()?.as_mut().ping().map_err(Error::from)
    }

    fn execute(&self, sql: &str, params: Params) -> Result<()> {
        self.get_conn()?.exec_drop(sql, params).map_err(Error::from)
    }
}
