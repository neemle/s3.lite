//! PORT OF go-src/internal/event/target/postgresql.go (504 lines)

#![warn(unused_must_use)]

mod psql_stmt;
mod psql_conn;
mod constants;
mod postgre_sql_args;
mod postgre_sql_target;
#[cfg(feature = "postgres")]
mod psql_transport;

pub(crate) use psql_stmt::PsqlStmt;
pub use psql_conn::{is_conn_err, psql_conn_string, quote_conn_param, validate_psql_table_name};
#[cfg(feature = "postgres")]
pub use psql_conn::new_postgre_sql_target;
pub(crate) use constants::{
    ENV_POSTGRES_CONNECTION_STRING, ENV_POSTGRES_ENABLE, ENV_POSTGRES_FORMAT,
    ENV_POSTGRES_MAX_OPEN_CONNECTIONS, ENV_POSTGRES_QUEUE_DIR, ENV_POSTGRES_QUEUE_LIMIT,
    ENV_POSTGRES_TABLE, POSTGRES_CONNECTION_STRING, POSTGRES_FORMAT,
    POSTGRES_MAX_OPEN_CONNECTIONS, POSTGRES_QUEUE_DIR, POSTGRES_QUEUE_LIMIT, POSTGRES_TABLE,
};
pub use postgre_sql_args::PostgreSQLArgs;
#[cfg(feature = "postgres")]
pub use postgre_sql_target::PostgreSQLTarget;

