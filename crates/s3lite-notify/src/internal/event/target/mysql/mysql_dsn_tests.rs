use super::{MySQLArgs, mysql_parse_dsn, mysql_parse_dsn_for_dial, new_my_sql_target};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::pkg::net::parse_url;
use std::sync::Arc;

#[test]
fn mysql_uses_the_default_port_for_a_bracketed_ipv6_host() {
    let options = mysql_parse_dsn("notify@tcp([2001:db8::8])/objects").unwrap();

    assert_eq!(options.get_ip_or_hostname(), "[2001:db8::8]");
    assert_eq!(options.get_tcp_port(), 3306);
    assert_eq!(options.get_db_name(), Some("objects"));
}

#[test]
fn mysql_accepts_a_port_outside_the_tcp_range_in_a_dsn_and_cannot_connect_with_it() {
    let parsed = mysql_parse_dsn("notify@tcp(mysql.example:65536)/objects").unwrap();
    assert_eq!((parsed.get_ip_or_hostname().to_string(), parsed.get_tcp_port()), ("mysql.example".to_string(), 3306));

    for port in ["65536", "port"] {
        let error = mysql_parse_dsn_for_dial(&format!("notify@tcp(mysql.example:{port})/objects"))
            .err()
            .expect("a port that no TCP connection can use must fail the connection");
        assert!(error.to_string().contains("invalid MySQL TCP port"));
    }
    assert_eq!(mysql_parse_dsn_for_dial("notify@tcp(mysql.example:3307)/objects").unwrap().get_tcp_port(), 3307);
}

#[test]
fn mysql_selects_the_socket_named_by_a_unix_dsn() {
    let options = mysql_parse_dsn("notify@unix(/var/run/mysqld/mysqld.sock)/objects").unwrap();

    assert_eq!(options.get_socket(), Some("/var/run/mysqld/mysqld.sock"));
    assert_eq!(options.get_db_name(), Some("objects"));
}

#[test]
fn mysql_rejects_encryption_requests_when_the_client_cannot_use_tls() {
    for mode in ["false", "F"] {
        let cleartext = mysql_parse_dsn(&format!("notify@tcp(mysql.example:3306)/objects?tls={mode}")).unwrap();
        assert_eq!(cleartext.get_db_name(), Some("objects"));
    }

    for mode in ["true", "skip-verify", "preferred"] {
        let dsn = format!("notify@tcp(mysql.example:3306)/objects?parseTime=true&tls={mode}");
        let error = mysql_parse_dsn(&dsn).err().expect("a requested TLS mode requires support");
        assert!(error.to_string().contains("MySQL notification TLS"));
        assert!(!error.to_string().contains(&dsn));
    }
}

#[test]
fn mysql_rejects_configuration_with_raw_slashes_in_parameters() {
    for endpoint in ["notify@tcp(mysql.example:3306)", "notify@"] {
        let dsn = format!("{endpoint}/objects?tls=true&loc=America/New_York");
        assert!(mysql_parse_dsn(&dsn).is_err(), "a malformed DSN must not discard the TLS setting");
    }
    let valid = mysql_parse_dsn("notify:p/?ss@tcp(mysql.example:3306)/objects?tls=0").unwrap();
    assert_eq!(valid.get_pass(), Some("p/?ss"));
    assert_eq!(valid.get_db_name(), Some("objects"));
}

#[test]
fn mysql_defaults_only_the_unset_host_port_and_database() {
    for (dsn, host, database) in [
        ("/", "127.0.0.1", None),
        ("writer@tcp(mysql.example)/events", "mysql.example", Some("events")),
        ("writer@tcp(mysql.example:)/events", "mysql.example", Some("events")),
    ] {
        let options = mysql_parse_dsn(dsn).unwrap();
        assert_eq!(options.get_ip_or_hostname(), host);
        assert_eq!(options.get_tcp_port(), 3306);
        assert_eq!(options.get_db_name(), database);
    }
}

#[test]
fn mysql_passes_a_bracketed_ipv6_address_and_an_explicit_port_to_the_driver() {
    let options = mysql_parse_dsn("writer@tcp([2001:db8::8]:3308)/events").unwrap();
    assert_eq!(options.get_ip_or_hostname(), "[2001:db8::8]");
    assert_eq!(options.get_tcp_port(), 3308);
}

#[test]
fn mysql_split_fields_reach_the_driver_when_no_dsn_is_set() {
    for (user, password) in [("writer", "fixture"), ("writer", ""), ("", "fixture"), ("", "")] {
        let args = MySQLArgs {
            enable: true,
            table: "events".into(),
            database: "objects".into(),
            host: parse_url("mysql.example").unwrap(),
            port: "3307".into(),
            user: user.into(),
            password: password.into(),
            ..Default::default()
        };
        args.ensure_valid().unwrap();
        let target = new_my_sql_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
        let options = mysql_parse_dsn(&target.args.dsn).unwrap();
        assert_eq!(options.get_ip_or_hostname(), "mysql.example");
        assert_eq!(options.get_tcp_port(), 3307);
        assert_eq!(options.get_db_name(), Some("objects"));
        assert_eq!(options.get_user().unwrap_or_default(), user);
        assert_eq!(options.get_pass().unwrap_or_default(), password);
    }
}

#[tokio::test]
async fn mysql_creates_its_named_queue_and_reports_a_directory_that_cannot_be_opened() {
    let directory = QueueDirectory::new();
    let args = MySQLArgs {
        enable: true,
        table: "events".into(),
        dsn: "writer@tcp(mysql.example:3306)/events".into(),
        queue_dir: directory.path().to_string_lossy().into_owned(),
        queue_limit: 8,
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    let target = new_my_sql_target("archive", args.clone(), Arc::new(|_, _, _, _| {})).unwrap();
    assert!(directory.path().join("s3lite-mysql-archive").is_dir());
    assert_eq!(target.store().unwrap().length(), 0);
    target.close().unwrap();

    let file = directory.path().join("settings.json");
    std::fs::write(&file, "{}").unwrap();
    let args = MySQLArgs { queue_dir: file.to_string_lossy().into_owned(), ..args };
    let error = new_my_sql_target("archive", args, Arc::new(|_, _, _, _| {})).err().unwrap();
    assert!(error.to_string().contains("unable to initialize the queue store of MySQL `archive`"));
}
