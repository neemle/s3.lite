//! PORT OF go-src/internal/event/target/mysql.go (439 lines)

#![warn(unused_must_use)]

mod sql_stmt;
mod constants;
mod mysql_dsn;
mod my_sql_args;
mod my_sql_target;

pub(crate) use sql_stmt::SqlStmt;
pub(crate) use constants::{
    ENV_MY_SQLDSN_STRING, ENV_MY_SQL_ENABLE, ENV_MY_SQL_FORMAT, ENV_MY_SQL_MAX_OPEN_CONNECTIONS,
    ENV_MY_SQL_QUEUE_DIR, ENV_MY_SQL_QUEUE_LIMIT, ENV_MY_SQL_TABLE, MYSQL_CREATE_ACCESS_TABLE,
    MYSQL_CREATE_NAMESPACE_TABLE, MYSQL_DELETE_ROW, MYSQL_INSERT_ROW, MYSQL_TABLE_EXISTS,
    MYSQL_UPDATE_ROW, MY_SQLDSN_STRING, MY_SQL_FORMAT, MY_SQL_MAX_OPEN_CONNECTIONS,
    MY_SQL_QUEUE_DIR, MY_SQL_QUEUE_LIMIT, MY_SQL_TABLE,
};
#[cfg(feature = "mysql")]
pub use mysql_dsn::{mysql_parse_dsn, new_my_sql_target};
pub use my_sql_args::MySQLArgs;
#[cfg(feature = "mysql")]
pub use my_sql_target::MySQLTarget;

use mysql_dsn::{mysql_fmt, prepared};
