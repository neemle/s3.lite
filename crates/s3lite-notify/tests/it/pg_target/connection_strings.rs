//! How a connection string is read, seen through where the target connects and what it refuses.
use crate::common::{clean, is_not_connected};
use crate::pg_target::error_format::quiet;
use crate::pg_target::postgres::Postgres;
use s3lite_notify::internal::event::target::{self, PostgreSQLArgs, PostgreSQLTarget};
use std::sync::Arc;

fn target_of(connection_string: &str) -> Arc<PostgreSQLTarget> {
    let connection_string = connection_string.to_string();
    let args = PostgreSQLArgs { enable: true, format: "namespace".to_string(), connection_string, table: "events".to_string(), ..Default::default() };
    target::new_postgre_sql_target("conn", args, quiet()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quoted_and_escaped_values_and_url_queries_reach_the_server() {
    let _e = clean();
    let postgres = Postgres::start();
    let (_, port) = postgres.address.rsplit_once(':').unwrap();
    for connection_string in [
        format!("host = 127.0.0.1 port={port} user='events user' application_name=a\\ b sslmode=disable"),
        format!("hostaddr=127.0.0.1 port={port} user='it\\'s' dbname='' sslmode=disable sslrootcert=''"),
        format!("postgres://events@127.0.0.1:{port}/events?sslmode=disable"),
        format!("postgres://events:pa%3Fss@127.0.0.1:{port}/events?application_name=x&sslmode=disable"),
    ] {
        let target = target_of(&connection_string);
        assert!(target.is_active().unwrap(), "{connection_string}");
        target.close().unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_socket_directory_is_dialled_without_tls() {
    let _e = clean();
    let error = target_of("host=/nonexistent user=events sslmode=verify-full").is_active().unwrap_err();
    let error = format!("{error:#}");
    assert!(!error.contains("TLS") && !error.contains("certificate"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_string_that_cannot_be_read_is_an_error() {
    let _e = clean();
    for (connection_string, text) in [
        ("host=db.test sslmode=allow", "unsupported sslmode `allow`"),
        ("host=db.test user='open", "invalid connection string"),
        ("host=db.test lonely", "invalid connection string"),
        ("host=db.test user=trailing\\", "invalid connection string"),
        ("host=db.test port=many", "port"),
        ("postgres://db.test:many/events", "port"),
    ] {
        let error = target_of(connection_string).is_active().unwrap_err();
        assert!(!is_not_connected(&error), "{connection_string}: {error}");
        assert!(format!("{error:#}").contains(text), "{connection_string}: {error:#}");
    }
}
