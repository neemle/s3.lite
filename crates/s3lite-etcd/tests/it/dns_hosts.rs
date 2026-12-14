//! CoreDNS domain addresses that name no usable host are refused by the constructor.
use crate::fake_etcd::FakeEtcd;
use s3lite_etcd::EtcdConfig;
use s3lite_etcd::internal::config::dns;
use std::collections::HashSet;
use std::time::Duration;

async fn construction_error(fake: &FakeEtcd, address: &str) -> String {
    let config = EtcdConfig { endpoints: vec![fake.endpoint().to_string()], dial_timeout: Duration::from_secs(5), ..Default::default() };
    let setters = vec![
        dns::domain_names(vec!["example.com".into()]),
        dns::domain_i_ps(HashSet::from([address.to_string()])),
    ];
    match dns::new_core_dns(config, setters).await {
        Ok(_) => panic!("{address:?} was accepted"),
        Err(error) => error.to_string(),
    }
}

#[tokio::test]
async fn a_port_without_a_host_is_refused() {
    let fake = FakeEtcd::start().await;
    let error = construction_error(&fake, ":9000").await;
    assert_eq!(error, "empty CoreDNS host in \":9000\"");
}

#[tokio::test]
async fn an_address_that_is_neither_an_ip_nor_a_host_and_port_is_refused() {
    let fake = FakeEtcd::start().await;
    let error = construction_error(&fake, "[2001:db8::42:443").await;
    assert!(error.contains("missing ']' in address"), "{error}");
}
