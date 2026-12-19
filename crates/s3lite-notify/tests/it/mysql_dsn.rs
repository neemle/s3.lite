//! The data source names of the MySQL target.
use s3lite_notify::internal::event::target::mysql_parse_dsn;

#[test]
fn the_network_of_a_dsn_is_a_unix_socket_or_a_tcp_address() {
    let socket = mysql_parse_dsn("events:pw@unix(/run/mysql.sock)/audit").unwrap();
    assert_eq!(socket.get_socket(), Some("/run/mysql.sock"));
    assert_eq!(socket.get_db_name(), Some("audit"));

    for (dsn, host, port) in [
        ("u@tcp(db.test:3307)/audit", "db.test", 3307),
        ("u@tcp(db.test:)/audit", "db.test", 3306),
        ("u@tcp(db.test)/audit", "db.test", 3306),
        ("u@tcp/audit", "127.0.0.1", 3306),
    ] {
        let options = mysql_parse_dsn(dsn).unwrap();
        assert_eq!((options.get_ip_or_hostname().as_ref(), options.get_tcp_port()), (host, port), "{dsn}");
    }
    assert_eq!(mysql_parse_dsn("u@tcp([::1])/audit").unwrap().get_tcp_port(), 3306);
}

#[test]
fn an_address_that_could_hide_settings_is_refused() {
    for dsn in ["u@tcp(db.test/audit", "u@tcp?tls=true/audit", "u@tcp)/audit", "u@a/b/audit"] {
        let error = mysql_parse_dsn(dsn).unwrap_err().to_string();
        assert_eq!(error, "invalid DSN: malformed MySQL network address", "{dsn}");
    }
}

#[test]
fn a_dsn_that_asks_for_tls_is_refused_and_one_that_declines_it_is_not() {
    for value in ["true", "skip-verify", "preferred"] {
        let error = mysql_parse_dsn(&format!("u@tcp(db.test)/audit?tls={value}")).unwrap_err().to_string();
        assert_eq!(error, "MySQL notification TLS is unsupported by this build");
    }
    for value in ["0", "false", "F"] {
        assert!(mysql_parse_dsn(&format!("u@tcp(db.test)/audit?tls={value}")).is_ok(), "{value}");
    }
}
