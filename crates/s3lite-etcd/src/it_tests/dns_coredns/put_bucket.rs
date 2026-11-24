use crate::it_tests::common::{cfg_for, core_dns, dead_endpoint};
use crate::it_tests::gateway::Gateway;
use crate::internal::config::dns;
use crate::internal::config::dns::{
    EtcdOption, SrvRecord, Store, core_dns_path, domain_i_ps, domain_names, domain_port,
};
use std::collections::HashSet;
use std::sync::Arc;

pub(super) fn opts(domains: &[&str], ips: &[&str], prefix: &str) -> Vec<EtcdOption> {
    vec![
        domain_names(domains.iter().map(std::string::ToString::to_string).collect()),
        domain_i_ps(ips.iter().map(std::string::ToString::to_string).collect::<HashSet<_>>()),
        domain_port("9000".to_string()),
        core_dns_path(prefix),
    ]
}

pub(super) async fn store(gw: &Gateway, domains: &[&str], ips: &[&str]) -> Arc<dyn Store> {
    core_dns(gw, opts(domains, ips, "/skydns")).await.unwrap()
}

#[tokio::test]
async fn put_writes_one_skydns_record_per_domain_and_ip() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com", "example.org"], &["10.0.0.1", "10.0.0.2"]).await;
    test_store.put("photos").await.unwrap();
    assert_eq!(
        gw.keys(),
        [
            "/skydns/com/example/photos/10.0.0.1",
            "/skydns/com/example/photos/10.0.0.2",
            "/skydns/org/example/photos/10.0.0.1",
            "/skydns/org/example/photos/10.0.0.2",
        ]
    );
    let rec: SrvRecord = serde_json::from_str(&gw.get("/skydns/com/example/photos/10.0.0.2").unwrap()).unwrap();
    assert_eq!(rec.host, "10.0.0.2");
    assert_eq!(rec.port.unwrap().as_i64(), Some(9000));
    assert_eq!(rec.ttl, dns::DEFAULT_TTL);
}

#[tokio::test]
async fn put_replaces_the_records_of_an_earlier_put() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    test_store.put("photos").await.unwrap();
    gw.put("/skydns/com/example/photos/10.9.9.9", "{\"host\":\"10.9.9.9\"}");
    test_store.put("photos").await.unwrap();
    assert_eq!(
        gw.keys(),
        ["/skydns/com/example/photos/10.0.0.1"],
        "stale records of the bucket are deleted first"
    );
}

#[tokio::test]
async fn put_never_touches_a_bucket_whose_name_is_a_prefix_of_another() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    test_store.put("photos2").await.unwrap();
    test_store.put("photos").await.unwrap();
    assert_eq!(
        gw.keys(),
        [
            "/skydns/com/example/photos/10.0.0.1",
            "/skydns/com/example/photos2/10.0.0.1"
        ]
    );
}

#[tokio::test]
async fn the_coredns_path_option_moves_the_whole_tree() {
    let gw = Gateway::start().await;
    let test_core_dns = core_dns(
        &gw,
        opts(&["example.com"], &["10.0.0.1"], "/custom/dns"),
    )
    .await
    .unwrap();
    test_core_dns.put("b").await.unwrap();
    assert_eq!(gw.keys(), ["/custom/dns/com/example/b/10.0.0.1"]);
    let none = core_dns(&gw, opts(&["example.com"], &["10.0.0.1"], ""))
        .await
        .unwrap();
    none.put("c").await.unwrap();
    assert!(gw.keys().contains(&"/com/example/c/10.0.0.1".to_string()));
}

#[tokio::test]
async fn get_returns_the_records_of_exactly_that_bucket() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1", "10.0.0.2"]).await;
    test_store.put("b").await.unwrap();
    test_store.put("b2").await.unwrap();
    let mut recs = test_store.get_value("b").await.unwrap();
    recs.sort_by(|rec, right_rec| rec.host.cmp(&right_rec.host));
    assert_eq!(
        recs.iter().map(|record| record.host.as_str()).collect::<Vec<_>>(),
        ["10.0.0.1", "10.0.0.2"]
    );
    assert!(recs.iter().all(|record| record.key.is_empty()), "an exact match has no sub-key");
}

#[tokio::test]
async fn get_of_an_unknown_bucket_is_no_entries_found() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    assert_eq!(test_store.get_value("ghost").await.unwrap_err().to_string(), dns::DnsError::NoEntriesFound.to_string());
}

#[tokio::test]
async fn list_groups_the_records_by_bucket_and_skips_the_server_entry() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    test_store.put("alpha").await.unwrap();
    test_store.put("beta").await.unwrap();
    // the entry of the server itself lives directly below the domain: not a bucket
    gw.put("/skydns/com/example/10.0.0.1", "{\"host\":\"10.0.0.1\"}");
    let all = test_store.list_all().await.unwrap();
    let mut names: Vec<&String> = all.keys().collect();
    names.sort();
    assert_eq!(names, ["alpha", "beta"]);
    assert_eq!(all["alpha"].len(), 1);
    assert_eq!(all["alpha"][0].host, "10.0.0.1");
}

#[tokio::test]
async fn list_of_an_unknown_domain_is_domain_missing() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    assert_eq!(test_store.list_all().await.unwrap_err().to_string(), dns::DnsError::DomainMissing.to_string());
}

#[tokio::test]
async fn delete_removes_every_record_of_the_bucket_only() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1", "10.0.0.2"]).await;
    test_store.put("b").await.unwrap();
    test_store.put("b2").await.unwrap();
    test_store.delete("b").await.unwrap();
    assert_eq!(
        gw.keys(),
        ["/skydns/com/example/b2/10.0.0.1", "/skydns/com/example/b2/10.0.0.2"]
    );
    test_store.delete("b").await.unwrap();
}

#[tokio::test]
async fn delete_record_removes_a_single_ip_of_a_bucket() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1", "10.0.0.2"]).await;
    test_store.put("b").await.unwrap();
    let rec = SrvRecord {
        key: "b".into(),
        host: "10.0.0.1".into(),
        ..Default::default()
    };
    test_store.delete_record(rec).await.unwrap();
    assert_eq!(gw.keys(), ["/skydns/com/example/b/10.0.0.2"]);
}

#[tokio::test]
async fn a_failed_put_removes_the_record_it_just_tried_to_write() {
    let gw = Gateway::start().await;
    gw.state.lock().fail_path = Some(("/v3/kv/put".into(), "no space".into()));
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    let error = test_store.put("b").await.unwrap_err().to_string();
    assert_eq!(error, "no space");
    let deletes = gw.calls("/v3/kv/deleterange");
    assert_eq!(
        deletes.len(),
        2,
        "the clean-up before the write and the roll-back after the failure"
    );
    assert!(
        deletes[1].body["range_end"] == "",
        "the roll-back deletes exactly the one key"
    );
}

#[tokio::test]
async fn ports_are_stripped_from_the_domain_ips() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1:9000", "[::1]:9000", "10.0.0.3"]).await;
    test_store.put("b").await.unwrap();
    assert_eq!(
        gw.keys(),
        [
            "/skydns/com/example/b/10.0.0.1",
            "/skydns/com/example/b/10.0.0.3",
            "/skydns/com/example/b/::1"
        ]
    );
}

#[tokio::test]
async fn the_constructor_insists_on_domain_names_and_ips() {
    let gw = Gateway::start().await;
    let no_names = core_dns(&gw, opts(&[], &["10.0.0.1"], "/skydns")).await;
    assert_eq!(no_names.err().unwrap().to_string(), "invalid argument");
    let no_ips = core_dns(&gw, opts(&["example.com"], &[], "/skydns")).await;
    assert_eq!(no_ips.err().unwrap().to_string(), "invalid argument");
    let nothing = core_dns(&gw, vec![]).await;
    assert!(nothing.is_err());
}

#[tokio::test]
async fn the_constructor_needs_a_reachable_etcd() {
    let error = dns::new_core_dns(
        cfg_for(&dead_endpoint()),
        opts(&["example.com"], &["10.0.0.1"], "/skydns"),
    )
    .await;
    assert!(error.is_err());
}

#[tokio::test]
async fn a_record_that_is_not_json_is_an_error_not_a_skipped_entry() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    gw.put("/skydns/com/example/b/10.0.0.1", "this is not json");
    assert!(test_store.get_value("b").await.is_err());
    assert!(test_store.list_all().await.is_err());
}

#[tokio::test]
async fn server_errors_surface_from_every_operation() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    gw.state.lock().fail = Some("down".into());
    assert_eq!(test_store.get_value("b").await.unwrap_err().to_string(), "down");
    assert_eq!(test_store.list_all().await.unwrap_err().to_string(), "down");
    assert_eq!(test_store.put("b").await.unwrap_err().to_string(), "down");
    assert_eq!(test_store.delete("b").await.unwrap_err().to_string(), "down");
    let rec = SrvRecord {
        key: "b".into(),
        host: "h".into(),
        ..Default::default()
    };
    assert_eq!(test_store.delete_record(rec).await.unwrap_err().to_string(), "down");
}

#[tokio::test]
async fn string_and_close_describe_the_store() {
    let gw = Gateway::start().await;
    let test_store = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    assert_eq!(test_store.string(), "etcdDNS");
    test_store.close().await.unwrap();
}
