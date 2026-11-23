//! PORT OF go-src/internal/event/target/postgresql.go (504 lines)

#![warn(unused_must_use)]

mod psql_stmt;
mod psql_conn;
mod constants;
mod postgre_sql_args;
mod postgre_sql_target;

pub(crate) use psql_stmt::PsqlStmt;
pub use psql_conn::{is_conn_err, psql_conn_string, quote_conn_param, validate_psql_table_name};
#[cfg(feature = "postgres")]
pub use psql_conn::new_postgre_sql_target;
pub(crate) use psql_conn::err_invalid_psql_tablename;
pub(crate) use constants::{
    ENV_POSTGRES_CONNECTION_STRING, ENV_POSTGRES_ENABLE, ENV_POSTGRES_FORMAT,
    ENV_POSTGRES_MAX_OPEN_CONNECTIONS, ENV_POSTGRES_QUEUE_DIR, ENV_POSTGRES_QUEUE_LIMIT,
    ENV_POSTGRES_TABLE, POSTGRES_CONNECTION_STRING, POSTGRES_FORMAT,
    POSTGRES_MAX_OPEN_CONNECTIONS, POSTGRES_QUEUE_DIR, POSTGRES_QUEUE_LIMIT, POSTGRES_TABLE,
    PSQL_CREATE_ACCESS_TABLE, PSQL_CREATE_NAMESPACE_TABLE, PSQL_DELETE_ROW, PSQL_INSERT_ROW,
    PSQL_TABLE_EXISTS, PSQL_UPDATE_ROW,
};
pub use postgre_sql_args::PostgreSQLArgs;
#[cfg(feature = "postgres")]
pub use postgre_sql_target::PostgreSQLTarget;

use psql_conn::{prepared, psql_block, psql_fmt};
