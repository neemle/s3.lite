use super::*;

fn endpoints(list: &[&str]) -> Vec<String> {
    list.iter().map(|endpoint| (*endpoint).to_string()).collect()
}

#[test]
fn a_field_is_right_justified_in_the_width_of_its_format() {
    assert_eq!(sprintf_s("%5s", "ab"), "   ab");
    assert_eq!(sprintf_s("%s", "ab"), "ab", "a format without a width keeps the text");
    assert_eq!(get_format_str(5, 2), "%7s");
    assert_eq!(sprintf_s(&get_format_str("eu-west".len(), 2), "eu-west"), "  eu-west");
}

#[test]
fn an_address_is_split_into_host_and_port() {
    assert_eq!(net_split_host_port("node:9000").unwrap(), ("node".to_string(), "9000".to_string()));
    assert_eq!(net_split_host_port("[::1]:80").unwrap(), ("::1".to_string(), "80".to_string()));
    assert!(net_split_host_port("node").unwrap_err().to_string().contains("missing port"));
    assert!(net_split_host_port("a:b:c").unwrap_err().to_string().contains("too many colons"));
    assert!(net_split_host_port("[::1").unwrap_err().to_string().contains("missing ']'"));
    assert!(net_split_host_port("[::1]80").unwrap_err().to_string().contains("missing port"));
}

#[test]
fn only_a_real_ipv6_address_is_ipv6() {
    assert!(is_i_pv6("::1"));
    assert!(is_i_pv6("[::1]:9000"));
    assert!(!is_i_pv6("127.0.0.1"));
    assert!(!is_i_pv6("127.0.0.1:9000"));
    assert!(!is_i_pv6("::ffff:10.0.0.1"), "an IPv4 mapped address is an IPv4 address");
    assert!(!is_i_pv6("node1"));
}

#[test]
fn standard_ports_are_not_shown_on_the_banner() {
    let single = endpoints(&["http://10.0.0.1:80"]);
    assert_eq!(strip_standard_ports(single.clone(), ""), single, "a single endpoint is shown as it is");

    let many = endpoints(&["http://10.0.0.1:80", "https://10.0.0.2:443", "http://10.0.0.3:9000", "http://[::1]:9000", "not a url"]);
    assert_eq!(strip_standard_ports(many.clone(), ""), endpoints(&["http://10.0.0.1", "https://10.0.0.2", "http://10.0.0.3:9000", "", ""]), "IPv6 endpoints are skipped without a host");
    let with_host = strip_standard_ports(many, "10.0.0.1");
    assert_eq!(with_host[3], "http://[::1]:9000", "they are shown when the server is bound to a host");

    let trailing = strip_standard_ports(endpoints(&["http://10.0.0.1:9000/", "http://10.0.0.2:80/"]), "");
    assert_eq!(trailing, endpoints(&["http://10.0.0.1:9000/", "http://10.0.0.2/"]), "a slash the caller wrote stays");
}

#[tokio::test]
async fn the_startup_message_prints_without_a_notification_system() {
    let app: App = Box::leak(Box::new(AppState::new()));
    print_object_api_msg();
    print_event_notifiers(app);
    print_server_common_msg(app, endpoints(&["http://127.0.0.1:9000"]));
    print_startup_message(app, endpoints(&["http://127.0.0.1:9000", "http://10.0.0.1:9000"]), None);
    print_startup_message(app, endpoints(&["http://127.0.0.1:9000"]), Some(anyhow!("etcd is down")));
}
