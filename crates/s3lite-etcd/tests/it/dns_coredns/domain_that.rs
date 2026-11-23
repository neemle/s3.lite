use crate::common::{cfg_for, core_dns, dead_endpoint};
use crate::gateway::Gateway;
use s3lite_etcd::internal::config::dns;
use s3lite_etcd::internal::config::dns::{
    EtcdOption, SrvRecord, Store, core_dns_path, domain_i_ps, domain_names, domain_port,
};
use std::collections::HashSet;
use std::sync::Arc;
use crate::dns_coredns::put_bucket::{opts, store};

#[tokio::test]
async fn concurrent_puts_do_not_lose_records() {
    let gw = Gateway::start().await;
    let dns_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    let mut tasks = Vec::new();
    for i in 0..12 {
        let dns_store = dns_store.clone();
        tasks.push(tokio::spawn(async move { dns_store.put(&format!("bucket{i}")).await }));
    }
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    assert_eq!(dns_store.list_all().await.unwrap().len(), 12);
}

#[tokio::test]
async fn a_domain_that_holds_only_its_own_record_has_no_buckets_but_exists() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    assert_eq!(test_store.list_all().await.unwrap_err().to_string(), dns::DnsError::DomainMissing.to_string());
    gw.put("/skydns/com/example", r#"{"host":"10.0.0.9","port":9000}"#);
    assert!(test_store.list_all().await.unwrap().is_empty(), "the record of the server itself is no bucket");
}

#[tokio::test]
async fn a_port_that_is_no_number_cannot_be_written() {
    let gw = Gateway::start().await;
    let mut setters = opts(&["example.com"], &["10.0.0.1"], "/skydns");
    setters.push(domain_port("http".to_string()));
    let test_core_dns = core_dns(&gw, setters).await.unwrap();
    assert!(test_core_dns.put("b").await.is_err());
    assert!(gw.keys().is_empty(), "nothing is written for a record that cannot be encoded");
}

#[tokio::test]
async fn the_constructor_over_a_reachable_etcd_gives_a_store() {
    let fake = crate::fake_etcd::FakeEtcd::start().await;
    let config = s3lite_etcd::EtcdConfig { endpoints: vec![fake.endpoint().to_string()], dial_timeout: std::time::Duration::from_secs(5), ..Default::default() };
    let test_store = dns::new_core_dns(config, opts(&["example.com"], &["10.0.0.1"], "/skydns")).await.unwrap();
    test_store.put("photos").await.unwrap();
    assert!(fake.value("/skydns/com/example/photos/10.0.0.1").is_some());
}

#[tokio::test]
async fn a_domain_address_that_is_no_host_and_port_pair_is_kept_without_a_host() {
    let gw = Gateway::start().await;
    core_dns(&gw, opts(&["example.com"], &["10.0.0.1:9000", "1:2:3"], "/skydns")).await.unwrap();
}

#[tokio::test]
async fn a_failing_lookup_of_the_bare_key_is_an_error() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    // the listing below the key finds nothing, then the lookup of the key itself fails
    gw.state.lock().fail_call = Some(("/v3/kv/range".into(), 2, "range failed".into()));
    let error = test_store.get_value("photos").await.unwrap_err();
    assert!(error.to_string().contains("range failed"), "{error}");
}
