use super::mysql_parse_dsn;

#[test]
fn mysql_uses_the_default_port_for_a_bracketed_ipv6_host() {
    let options = mysql_parse_dsn("notify@tcp([2001:db8::8])/objects").unwrap();

    assert_eq!(options.get_ip_or_hostname(), "[2001:db8::8]");
    assert_eq!(options.get_tcp_port(), 3306);
    assert_eq!(options.get_db_name(), Some("objects"));
}

#[test]
fn mysql_rejects_an_explicit_port_outside_the_tcp_range() {
    let error = mysql_parse_dsn("notify@tcp(mysql.example:65536)/objects")
        .err()
        .expect("an explicit port must fit in a TCP port field");

    assert!(error.to_string().contains("invalid MySQL TCP port"));
}

#[test]
fn mysql_selects_the_socket_named_by_a_unix_dsn() {
    let options = mysql_parse_dsn("notify@unix(/var/run/mysqld/mysqld.sock)/objects").unwrap();

    assert_eq!(options.get_socket(), Some("/var/run/mysqld/mysqld.sock"));
    assert_eq!(options.get_db_name(), Some("objects"));
}

#[test]
fn mysql_rejects_encryption_requests_when_the_client_cannot_use_tls() {
    let cleartext = mysql_parse_dsn("notify@tcp(mysql.example:3306)/objects?tls=false").unwrap();
    assert_eq!(cleartext.get_db_name(), Some("objects"));

    for mode in ["true", "skip-verify", "preferred"] {
        let dsn = format!("notify@tcp(mysql.example:3306)/objects?tls={mode}");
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
