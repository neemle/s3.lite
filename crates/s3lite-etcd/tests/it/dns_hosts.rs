//! CoreDNS domain addresses: those that name no usable host are refused by the constructor, a name without a port is
//! a host; a record without a name is no bucket.
use crate::common::core_dns;
use crate::fake_etcd::FakeEtcd;
use crate::gateway::Gateway;
use s3lite_etcd::EtcdConfig;
use s3lite_etcd::internal::config::dns;
use std::collections::HashSet;
use std::sync::Arc;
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

async fn store(gateway: &Gateway, address: &str) -> Arc<dyn dns::Store> {
    let setters = vec![
        dns::domain_names(vec!["example.com".into()]),
        dns::domain_i_ps(HashSet::from([address.to_string()])),
        dns::domain_port("9000".to_string()),
        dns::core_dns_path("/skydns"),
    ];
    core_dns(gateway, setters).await.unwrap()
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

#[tokio::test]
async fn an_address_without_a_port_is_the_host_of_the_records() {
    let gateway = Gateway::start().await;
    let store = store(&gateway, "gateway.example.internal").await;
    store.put("photos").await.unwrap();
    let written = gateway.get("/skydns/com/example/photos/gateway.example.internal").expect("one record");
    let record: dns::SrvRecord = serde_json::from_str(&written).unwrap();
    assert_eq!(record.host, "gateway.example.internal");
}

#[tokio::test]
async fn a_record_whose_name_is_empty_is_no_bucket() {
    let gateway = Gateway::start().await;
    let store = store(&gateway, "10.0.0.9").await;
    // two separators between the domain and the host leave no name in between
    gateway.put("/skydns/com/example//10.0.0.9", r#"{"host":"10.0.0.9","port":9000}"#);
    assert!(store.list_all().await.unwrap().is_empty());
}
