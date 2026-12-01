use crate::prelude::{Error, Result};
use mysql::prelude::Queryable;
use mysql::{Opts, Params, Pool};
use std::sync::Arc;

pub(super) type Connection = Arc<dyn MySqlConnection>;
pub(super) type Dial = Arc<dyn Fn(Opts) -> Result<Connection> + Send + Sync>;

pub(super) trait MySqlConnection: Send + Sync {
    fn ping(&self) -> Result<()>;
    fn execute(&self, sql: &str, params: Params) -> Result<()>;
}

pub(super) fn connect(options: Opts) -> Result<Connection> {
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
