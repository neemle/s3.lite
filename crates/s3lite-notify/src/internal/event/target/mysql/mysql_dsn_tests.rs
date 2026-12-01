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
