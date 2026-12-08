use super::{PostgreSQLArgs, is_conn_err, new_postgre_sql_target, psql_conn_string, validate_psql_table_name};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::pkg::net::parse_host;
use std::sync::Arc;

#[test]
fn postgres_connection_fields_round_trip_a_role_and_password_with_spaces() {
    let settings = PostgreSQLArgs {
        enable: true,
        host: parse_host("postgres.example").unwrap(),
        port: "5438".into(),
        username: "archive writer".into(),
        password: r"archive's \ report".into(),
        database: "events".into(),
        table: r#""Object Journal""#.into(),
        ..Default::default()
    };
    settings.ensure_valid().unwrap();
    let expected_password = settings.password.clone();
    let destination = new_postgre_sql_target("archive", settings, Arc::new(|_, _, _, _| {})).unwrap();

    let prepared: tokio_postgres::Config = destination.conn_string.parse().unwrap();

    assert_eq!(prepared.get_user(), Some("archive writer"));
    assert_eq!(prepared.get_password(), Some(expected_password.as_bytes()));
    assert_eq!(prepared.get_dbname(), Some("events"));
    assert_eq!(prepared.get_ports(), &[5438]);
    assert!(matches!(prepared.get_hosts(), [tokio_postgres::config::Host::Tcp(host)] if host == "postgres.example"));
    assert_eq!(destination.name(), "archive:postgresql");
    assert!(destination.store().is_none());
}

#[test]
fn postgres_keeps_an_explicit_connection_string_and_validates_table_names() {
    let explicit = "host=pg.example dbname=events sslmode=disable";
    let args = PostgreSQLArgs { connection_string: explicit.into(), ..Default::default() };
    assert_eq!(psql_conn_string(&args), explicit);
    for name in ["events_2026", r#""Object Journal""#] {
        assert!(validate_psql_table_name(name).is_ok(), "{name}");
    }
    let error = validate_psql_table_name("Object Journal").unwrap_err();
    assert_eq!(error.to_string(), "invalid PostgreSQL table");
}

#[test]
fn postgres_split_fields_require_a_port_the_driver_can_parse() {
    let mut args = PostgreSQLArgs {
        enable: true,
        host: parse_host("postgres.example").unwrap(),
        database: "events".into(),
        table: "events".into(),
        ..Default::default()
    };

    for port in ["-1", "65536"] {
        args.port = port.into();
        assert_eq!(args.ensure_valid().unwrap_err().to_string(), "invalid port", "{port}");
    }

    args.port = "5432".into();
    args.ensure_valid().unwrap();
    let driver: tokio_postgres::Config = psql_conn_string(&args).parse().unwrap();
    assert_eq!(driver.get_ports(), &[5432]);
}

#[test]
fn postgres_settings_reject_missing_or_inconsistent_fields() {
    assert!(PostgreSQLArgs::default().ensure_valid().is_ok());
    let mut args = PostgreSQLArgs { enable: true, ..Default::default() };
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "empty table name");

    args.table = "events".into();
    args.format = "unknown".into();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "unrecognized format value");
    args.format = "access".into();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "unspecified port");

    args.port = "5432".into();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "database unspecified");
    args.database = "events".into();
    args.queue_dir = "queue/events".into();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");

    args.queue_dir.clear();
    args.max_open_connections = -1;
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "maxOpenConnections cannot be less than zero");
}

#[test]
fn postgres_can_leave_the_host_to_the_driver_default() {
    let args = PostgreSQLArgs {
        port: "5432".into(),
        database: "events".into(),
        ..Default::default()
    };
    let driver: tokio_postgres::Config = psql_conn_string(&args).parse().unwrap();
    assert!(driver.get_hosts().is_empty());
    assert_eq!(driver.get_dbname(), Some("events"));
    assert_eq!(driver.get_ports(), &[5432]);
}

#[test]
fn a_closed_postgres_statement_indicates_an_offline_target() {
    assert!(is_conn_err(&anyhow::anyhow!("sql: statement is closed")));
    assert!(!is_conn_err(&anyhow::anyhow!("permission denied for table events")));
}

#[test]
fn postgres_table_names_support_dollar_suffixes_and_quoted_spaces() {
    for table in ["_events", "object$events", r#""daily events""#] {
        assert!(validate_psql_table_name(table).is_ok(), "{table}");
    }
    for table in ["1events", "$events", r#""""#, r#""a"b""#] {
        assert_eq!(validate_psql_table_name(table).unwrap_err().to_string(), "invalid PostgreSQL table", "{table}");
    }
}

#[tokio::test]
async fn postgres_constructs_its_named_disk_queue_and_reports_an_unusable_queue_path() {
    let root = QueueDirectory::new();
    let args = PostgreSQLArgs {
        enable: true,
        table: "events".into(),
        connection_string: "host=postgres.example dbname=events".into(),
        queue_dir: root.path().to_string_lossy().into_owned(),
        queue_limit: 8,
        ..Default::default()
    };
    let target = new_postgre_sql_target("archive", args.clone(), Arc::new(|_, _, _, _| {})).unwrap();
    assert!(root.path().join("s3lite-postgresql-archive").is_dir());
    assert_eq!(target.store().unwrap().length(), 0);
    target.close().unwrap();

    let settings_file = root.path().join("settings.json");
    std::fs::write(&settings_file, "{}").unwrap();
    let args = PostgreSQLArgs { queue_dir: settings_file.to_string_lossy().into_owned(), ..args };
    let error = new_postgre_sql_target("archive", args, Arc::new(|_, _, _, _| {})).err().unwrap();
    assert!(error.to_string().contains("unable to initialize the queue store of PostgreSQL `archive`"));
}
