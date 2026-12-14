use std::net::{IpAddr};
use std::sync::Arc;
use std::time::Duration;
use s3lite_kernel::domain::kernel::hostaddr::{DnsCache, is_host_ip, sort_i_ps};

#[test]
fn is_host_ip_accepts_literals_with_port_and_zone() {
    assert!(is_host_ip("127.0.0.1"));
    assert!(is_host_ip("127.0.0.1:9000"));
    assert!(is_host_ip("::1"));
    assert!(is_host_ip("[fe80::1%eth0]:9000"));
    assert!(!is_host_ip("localhost"));
    assert!(!is_host_ip("example.com:9000"));
}

#[test]
fn sort_ips_prefers_higher_last_octet_and_puts_loopback_last() {
    let got = sort_i_ps(vec!["127.0.0.1".into(), "192.168.1.5".into(), "10.0.0.20".into()]);
    assert_eq!(got, vec!["10.0.0.20", "192.168.1.5", "127.0.0.1"]);
    assert_eq!(sort_i_ps(vec!["only".into()]), vec!["only"]);
}

#[test]
fn sort_ips_keeps_non_ip_entries_first() {
    let got = sort_i_ps(vec!["10.0.0.1".into(), "node-a".into(), "10.0.0.9".into()]);
    assert_eq!(got, vec!["node-a", "10.0.0.9", "10.0.0.1"]);
}

#[test]
fn sort_ips_orders_native_ipv6_addresses_by_last_byte_instead_of_panicking() {
    let got = sort_i_ps(vec!["2001:db8::1".into(), "2001:db8::2".into(), "::1".into()]);
    assert_eq!(got, vec!["2001:db8::2", "2001:db8::1", "::1"]);
}

#[tokio::test]
async fn a_cache_of_the_system_resolver_answers_for_a_name_the_operating_system_knows() {
    let addresses = DnsCache::new(Duration::from_secs(5)).lookup_host("localhost").await.unwrap();

    assert!(addresses.iter().all(|address| address.parse::<IpAddr>().is_ok()), "{addresses:?}");
    assert!(addresses.iter().any(|address| address.parse::<IpAddr>().unwrap().is_loopback()), "{addresses:?}");
}
