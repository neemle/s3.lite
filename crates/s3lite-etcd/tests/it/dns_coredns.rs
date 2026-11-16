//! `internal::config::dns` CoreDNS store against the fake gateway: the records it writes, finds and removes, and the
//! key layout they live under (`/<coredns_path>/<reversed domain labels>/<bucket>/<ip>`).
use crate::common::{cfg_for, dead_endpoint};
use crate::gateway::Gateway;
use s3lite_etcd::internal::config::dns::{
    self, CoreDNSPath, DomainIPs, DomainNames, DomainPort, EtcdOption, SrvRecord, Store,
};
use std::collections::HashSet;
use std::sync::Arc;

fn opts(domains: &[&str], ips: &[&str], prefix: &str) -> Vec<EtcdOption> {
    vec![
        DomainNames(domains.iter().map(|d| d.to_string()).collect()),
        DomainIPs(ips.iter().map(|d| d.to_string()).collect::<HashSet<_>>()),
        DomainPort("9000".to_string()),
        CoreDNSPath(prefix),
    ]
}

async fn store(gw: &Gateway, domains: &[&str], ips: &[&str]) -> Arc<dyn Store> {
    dns::NewCoreDNS(cfg_for(&gw.endpoint), opts(domains, ips, "/skydns"))
        .await
        .unwrap()
}

#[tokio::test]
async fn put_writes_one_skydns_record_per_domain_and_ip() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com", "example.org"], &["10.0.0.1", "10.0.0.2"]).await;
    s.Put("photos").await.unwrap();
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
    assert_eq!(rec.Host, "10.0.0.2");
    assert_eq!(rec.Port.unwrap().as_i64(), Some(9000));
    assert_eq!(rec.TTL, dns::defaultTTL);
}

#[tokio::test]
async fn put_replaces_the_records_of_an_earlier_put() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    s.Put("photos").await.unwrap();
    gw.put("/skydns/com/example/photos/10.9.9.9", "{\"host\":\"10.9.9.9\"}");
    s.Put("photos").await.unwrap();
    assert_eq!(
        gw.keys(),
        ["/skydns/com/example/photos/10.0.0.1"],
        "stale records of the bucket are deleted first"
    );
}

#[tokio::test]
async fn put_never_touches_a_bucket_whose_name_is_a_prefix_of_another() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    s.Put("photos2").await.unwrap();
    s.Put("photos").await.unwrap();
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
    let s = dns::NewCoreDNS(
        cfg_for(&gw.endpoint),
        opts(&["example.com"], &["10.0.0.1"], "/custom/dns"),
    )
    .await
    .unwrap();
    s.Put("b").await.unwrap();
    assert_eq!(gw.keys(), ["/custom/dns/com/example/b/10.0.0.1"]);
    let none = dns::NewCoreDNS(cfg_for(&gw.endpoint), opts(&["example.com"], &["10.0.0.1"], ""))
        .await
        .unwrap();
    none.Put("c").await.unwrap();
    assert!(gw.keys().contains(&"/com/example/c/10.0.0.1".to_string()));
}

#[tokio::test]
async fn get_returns_the_records_of_exactly_that_bucket() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1", "10.0.0.2"]).await;
    s.Put("b").await.unwrap();
    s.Put("b2").await.unwrap();
    let mut recs = s.Get("b").await.unwrap();
    recs.sort_by(|a, b| a.Host.cmp(&b.Host));
    assert_eq!(
        recs.iter().map(|r| r.Host.as_str()).collect::<Vec<_>>(),
        ["10.0.0.1", "10.0.0.2"]
    );
    assert!(recs.iter().all(|r| r.Key.is_empty()), "an exact match has no sub-key");
}

#[tokio::test]
async fn get_of_an_unknown_bucket_is_no_entries_found() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    assert_eq!(s.Get("ghost").await.unwrap_err().to_string(), dns::DnsError::NoEntriesFound.to_string());
}

#[tokio::test]
async fn list_groups_the_records_by_bucket_and_skips_the_server_entry() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    s.Put("alpha").await.unwrap();
    s.Put("beta").await.unwrap();
    // the entry of the server itself lives directly below the domain: not a bucket
    gw.put("/skydns/com/example/10.0.0.1", "{\"host\":\"10.0.0.1\"}");
    let all = s.List().await.unwrap();
    let mut names: Vec<&String> = all.keys().collect();
    names.sort();
    assert_eq!(names, ["alpha", "beta"]);
    assert_eq!(all["alpha"].len(), 1);
    assert_eq!(all["alpha"][0].Host, "10.0.0.1");
}

#[tokio::test]
async fn list_of_an_unknown_domain_is_domain_missing() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    assert_eq!(s.List().await.unwrap_err().to_string(), dns::DnsError::DomainMissing.to_string());
}

#[tokio::test]
async fn delete_removes_every_record_of_the_bucket_only() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1", "10.0.0.2"]).await;
    s.Put("b").await.unwrap();
    s.Put("b2").await.unwrap();
    s.Delete("b").await.unwrap();
    assert_eq!(
        gw.keys(),
        ["/skydns/com/example/b2/10.0.0.1", "/skydns/com/example/b2/10.0.0.2"]
    );
    s.Delete("b").await.unwrap();
}

#[tokio::test]
async fn delete_record_removes_a_single_ip_of_a_bucket() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1", "10.0.0.2"]).await;
    s.Put("b").await.unwrap();
    let rec = SrvRecord {
        Key: "b".into(),
        Host: "10.0.0.1".into(),
        ..Default::default()
    };
    s.DeleteRecord(rec).await.unwrap();
    assert_eq!(gw.keys(), ["/skydns/com/example/b/10.0.0.2"]);
}

#[tokio::test]
async fn a_failed_put_removes_the_record_it_just_tried_to_write() {
    let gw = Gateway::start().await;
    gw.state.lock().fail_path = Some(("/v3/kv/put".into(), 500, "no space".into()));
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    let err = s.Put("b").await.unwrap_err().to_string();
    assert_eq!(err, "etcdserver: no space");
    let deletes = gw.calls("/v3/kv/deleterange");
    assert_eq!(
        deletes.len(),
        2,
        "the clean-up before the write and the roll-back after the failure"
    );
    assert!(
        deletes[1].body.get("range_end").is_none(),
        "the roll-back deletes exactly the one key"
    );
}

#[tokio::test]
async fn ports_are_stripped_from_the_domain_ips() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1:9000", "[::1]:9000", "10.0.0.3"]).await;
    s.Put("b").await.unwrap();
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
    let no_names = dns::NewCoreDNS(cfg_for(&gw.endpoint), opts(&[], &["10.0.0.1"], "/skydns")).await;
    assert_eq!(no_names.err().unwrap().to_string(), "invalid argument");
    let no_ips = dns::NewCoreDNS(cfg_for(&gw.endpoint), opts(&["example.com"], &[], "/skydns")).await;
    assert_eq!(no_ips.err().unwrap().to_string(), "invalid argument");
    let nothing = dns::NewCoreDNS(cfg_for(&gw.endpoint), vec![]).await;
    assert!(nothing.is_err());
}

#[tokio::test]
async fn the_constructor_needs_a_reachable_etcd() {
    let err = dns::NewCoreDNS(
        cfg_for(&dead_endpoint()),
        opts(&["example.com"], &["10.0.0.1"], "/skydns"),
    )
    .await;
    assert!(err.is_err());
}

#[tokio::test]
async fn a_record_that_is_not_json_is_an_error_not_a_skipped_entry() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    gw.put("/skydns/com/example/b/10.0.0.1", "this is not json");
    assert!(s.Get("b").await.is_err());
    assert!(s.List().await.is_err());
}

#[tokio::test]
async fn server_errors_surface_from_every_operation() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    gw.state.lock().fail = Some((500, "down".into()));
    assert_eq!(s.Get("b").await.unwrap_err().to_string(), "etcdserver: down");
    assert_eq!(s.List().await.unwrap_err().to_string(), "etcdserver: down");
    assert_eq!(s.Put("b").await.unwrap_err().to_string(), "etcdserver: down");
    assert_eq!(s.Delete("b").await.unwrap_err().to_string(), "etcdserver: down");
    let rec = SrvRecord {
        Key: "b".into(),
        Host: "h".into(),
        ..Default::default()
    };
    assert_eq!(s.DeleteRecord(rec).await.unwrap_err().to_string(), "etcdserver: down");
}

#[tokio::test]
async fn string_and_close_describe_the_store() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    assert_eq!(s.String(), "etcdDNS");
    s.Close().await.unwrap();
}

#[tokio::test]
async fn concurrent_puts_do_not_lose_records() {
    let gw = Gateway::start().await;
    let s = store(&gw, &["example.com"], &["10.0.0.1"]).await;
    let mut tasks = Vec::new();
    for i in 0..12 {
        let s = s.clone();
        tasks.push(tokio::spawn(async move { s.Put(&format!("bucket{i}")).await }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert_eq!(s.List().await.unwrap().len(), 12);
}
