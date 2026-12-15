//! CoreDNS domain addresses: an address that is no host and port pair keeps no host (as the original has it), a name without
//! a port is a host; a record without a name is no bucket.
use crate::common::core_dns;
use crate::gateway::Gateway;
use s3lite_etcd::internal::config::dns;
use std::collections::HashSet;
use std::sync::Arc;

async fn store(gateway: &Gateway, address: &str) -> Arc<dyn dns::Store> {
    let setters = vec![
        dns::domain_names(vec!["example.com".into()]),
        dns::domain_i_ps(HashSet::from([address.to_string()])),
        dns::domain_port("9000".to_string()),
        dns::core_dns_path("/skydns"),
    ];
    core_dns(gateway, setters).await.unwrap()
}

async fn host_written_for(address: &str) -> String {
    let gateway = Gateway::start().await;
    let store = store(&gateway, address).await;
    store.put("photos").await.unwrap();
    let keys = gateway.keys();
    assert_eq!(keys.len(), 1, "{keys:?}");
    let record: dns::SrvRecord = serde_json::from_str(&gateway.get(&keys[0]).expect("one record")).unwrap();
    record.host
}

#[tokio::test]
async fn a_port_without_a_host_gives_records_without_a_host() {
    assert_eq!(host_written_for(":9000").await, "");
}

#[tokio::test]
async fn an_address_that_is_neither_an_ip_nor_a_host_and_port_gives_records_without_a_host() {
    assert_eq!(host_written_for("[2001:db8::42:443").await, "");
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
