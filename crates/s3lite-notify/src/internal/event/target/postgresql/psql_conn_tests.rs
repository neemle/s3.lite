use super::{PostgreSQLArgs, new_postgre_sql_target, psql_conn_string, validate_psql_table_name};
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
