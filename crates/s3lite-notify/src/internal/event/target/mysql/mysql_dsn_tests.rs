use super::mysql_parse_dsn;

#[test]
fn mysql_uses_the_default_port_for_a_bracketed_ipv6_host() {
    let options = mysql_parse_dsn("notify@tcp([2001:db8::8])/objects").unwrap();

    assert_eq!(options.get_ip_or_hostname(), "[2001:db8::8]");
    assert_eq!(options.get_tcp_port(), 3306);
    assert_eq!(options.get_db_name(), Some("objects"));
}
