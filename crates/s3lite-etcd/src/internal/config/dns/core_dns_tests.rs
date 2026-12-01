use super::etcd_dns::new_core_dns_after_dial;
use super::*;
use crate::test_backend::{Reply, Request, client};
use crate::{EtcdClient, EtcdConfig};
use anyhow::anyhow;
use s3lite_time::Timestamp;
use std::future::ready;
use std::sync::Arc;

const ZONE: &str = "/dns/example/zone";
const CATALOG: &str = "/dns/example/zone/catalog";

fn core_dns_options() -> Vec<EtcdOption> {
    vec![
        domain_names(vec!["zone.example".into()]),
        domain_i_ps(["192.0.2.10:443".into()].into()),
        domain_port("443".into()),
        core_dns_path("/dns"),
    ]
}

fn store(etcd: EtcdClient) -> Arc<dyn Store> {
    new_core_dns_with(etcd, core_dns_options()).unwrap()
}

fn record(path: &str, ip: &str) -> (Vec<u8>, Vec<u8>) {
    let created = Timestamp::from_unix(1, 0).unwrap();
    (
        path.as_bytes().to_vec(),
        new_core_dns_msg(ip, "443", 30, created).unwrap(),
    )
}

#[test]
fn dns_paths_reverse_labels_and_preserve_escaped_dots() {
    assert_eq!(
        msg_path("catalog.zone.example.", "/tenant/./preview/../dns"),
        "/tenant/dns/example/zone/catalog"
    );
    assert_eq!(
        msg_path(r"archive\.west.example", "/dns"),
        r"/dns/example/archive\.west"
    );
    assert_eq!(
        msg_un_path(r"/dns/example/archive\.west/"),
        r"archive\.west.example.dns"
    );
    assert_eq!(msg_path(r"catalog.example\.", ""), r"/example\./catalog");
    assert_eq!(msg_path(".", "/dns"), "/dns");
    assert_eq!(msg_path("", "/dns"), "/dns");
}

#[tokio::test]
async fn the_dns_store_lists_buckets_and_lookup_ignores_longer_bucket_names() {
    let etcd = client("", |request| match request {
        Request::Range(key, true, false) if key == format!("{ZONE}/").as_bytes() => Ok(Reply::Entries(vec![
            record(&format!("{ZONE}/192.0.2.11"), "192.0.2.11"),
            record(&format!("{CATALOG}/192.0.2.10"), "192.0.2.10"),
            record(&format!("{CATALOG}-old/192.0.2.12"), "192.0.2.12"),
        ])),
        Request::Range(key, true, false) if key == CATALOG.as_bytes() => Ok(Reply::Entries(vec![
            record(&format!("{CATALOG}-old/192.0.2.12"), "192.0.2.12"),
            record(&format!("{CATALOG}/192.0.2.10"), "192.0.2.10"),
        ])),
        unexpected => panic!("unexpected DNS query {unexpected:?}"),
    });
    let dns = store(etcd);
    assert_eq!(dns.string(), "etcdDNS");
    let buckets = dns.list_all().await.unwrap();
    assert_eq!(buckets.len(), 2);
    assert_eq!(buckets["catalog"][0].host, "192.0.2.10");
    assert_eq!(buckets["catalog-old"][0].host, "192.0.2.12");
    let bucket = dns.get_value("catalog").await.unwrap();
    assert_eq!(bucket.len(), 1);
    assert_eq!(bucket[0].host, "192.0.2.10");
    dns.close().await.unwrap();
}

#[tokio::test]
async fn a_missing_bucket_and_a_missing_zone_have_distinct_results() {
    let etcd = client("", |request| match request {
        Request::Range(key, _, false) if key.starts_with(ZONE.as_bytes()) => Ok(Reply::Entries(Vec::new())),
        unexpected => panic!("unexpected DNS query {unexpected:?}"),
    });
    let dns = store(etcd);
    let missing = dns.get_value("catalog").await.unwrap_err();
    assert_eq!(missing.downcast_ref(), Some(&DnsError::NoEntriesFound));
    let missing = dns.list_all().await.unwrap_err();
    assert_eq!(missing.downcast_ref(), Some(&DnsError::DomainMissing));
}

#[tokio::test]
async fn the_dns_store_writes_a_service_record_and_removes_it_by_host() {
    let etcd = client("", |request| match request {
        Request::Delete(key, true) if key == format!("{CATALOG}/").as_bytes() => Ok(Reply::Done),
        Request::Delete(key, false) if key == format!("{CATALOG}/192.0.2.10").as_bytes() => Ok(Reply::Done),
        Request::Put(key, body, 0) => {
            assert_eq!(key, format!("{CATALOG}/192.0.2.10").as_bytes());
            let record: SrvRecord = serde_json::from_slice(&body).unwrap();
            assert_eq!(record.port.unwrap().as_u64(), Some(443));
            assert_eq!(record.host, "192.0.2.10");
            assert_eq!(record.ttl, DEFAULT_TTL);
            Ok(Reply::Done)
        }
        unexpected => panic!("unexpected DNS write {unexpected:?}"),
    });
    let dns = store(etcd);
    dns.put("catalog").await.unwrap();
    dns.delete_record(SrvRecord {
        key: "catalog".into(),
        host: "192.0.2.10".into(),
        ..Default::default()
    })
    .await
    .unwrap();
    dns.delete("catalog").await.unwrap();
}

#[tokio::test]
async fn a_failed_dns_write_removes_the_key_it_attempted_to_create() {
    let (notice, mut operations) = tokio::sync::mpsc::unbounded_channel();
    let etcd = client("", move |request| {
        let result = match &request {
            Request::Delete(..) => Ok(Reply::Done),
            Request::Put(..) => Err(anyhow!("quota exceeded")),
            unexpected => panic!("unexpected DNS write {unexpected:?}"),
        };
        notice.send(request).unwrap();
        result
    });
    assert_eq!(
        store(etcd).put("catalog").await.unwrap_err().to_string(),
        "quota exceeded"
    );
    assert_eq!(
        operations.recv().await,
        Some(Request::Delete(format!("{CATALOG}/").into_bytes(), true))
    );
    assert!(matches!(operations.recv().await, Some(Request::Put(_, _, 0))));
    assert_eq!(
        operations.recv().await,
        Some(Request::Delete(format!("{CATALOG}/192.0.2.10").into_bytes(), false))
    );
}

#[test]
fn coredns_requires_a_zone_and_address_and_rejects_a_non_numeric_service_port() {
    let etcd = client("", |request| panic!("constructor contacted etcd: {request:?}"));
    for options in [Vec::new(), vec![domain_names(vec!["zone.example".into()])]] {
        assert_eq!(
            new_core_dns_with(etcd.clone(), options).err().unwrap().to_string(),
            "invalid argument"
        );
    }
    let malformed = vec![
        domain_names(vec!["zone.example".into()]),
        domain_i_ps(["[2001:db8::1:443".into()].into()),
    ];
    let invalid = new_core_dns_with(etcd, malformed).err().unwrap();
    assert!(invalid.to_string().contains("missing ']' in address"));
    assert!(new_core_dns_msg("192.0.2.10", "https", 30, Timestamp::default()).is_err());
}

#[tokio::test]
async fn a_zone_with_an_exact_legacy_root_record_is_valid_and_has_no_buckets() {
    let dns = store(client("", |request| match request {
        Request::Range(key, true, false) if key == format!("{ZONE}/").as_bytes() => Ok(Reply::Entries(Vec::new())),
        Request::Range(key, false, false) if key == ZONE.as_bytes() => {
            Ok(Reply::Entries(vec![record(ZONE, "192.0.2.11")]))
        }
        unexpected => panic!("unexpected lookup {unexpected:?}"),
    }));
    assert!(dns.list_all().await.unwrap().is_empty());
}

#[tokio::test]
async fn the_dns_store_propagates_range_exact_lookup_and_record_decoding_failures() {
    let dns = store(client("", |request| match request {
        Request::Range(key, true, false) if key.ends_with(b"/range-denied") => Err(anyhow!("range permission denied")),
        Request::Range(key, true, false) if key.ends_with(b"/lookup-denied") => Ok(Reply::Entries(Vec::new())),
        Request::Range(key, false, false) if key.ends_with(b"/lookup-denied") => {
            Err(anyhow!("lookup permission denied"))
        }
        Request::Range(mut key, true, false) if key.ends_with(b"/damaged") => {
            key.extend_from_slice(b"/192.0.2.10");
            Ok(Reply::Entries(vec![(key, b"{truncated".to_vec())]))
        }
        unexpected => panic!("unexpected lookup {unexpected:?}"),
    }));
    assert_eq!(
        dns.get_value("range-denied").await.unwrap_err().to_string(),
        "range permission denied"
    );
    assert_eq!(
        dns.get_value("lookup-denied").await.unwrap_err().to_string(),
        "lookup permission denied"
    );
    assert!(
        dns.get_value("damaged")
            .await
            .unwrap_err()
            .downcast_ref::<serde_json::Error>()
            .is_some()
    );
}

#[tokio::test]
async fn dns_construction_preserves_bare_hostnames_and_reports_dial_failures() {
    let etcd = client("", |request| match request {
        Request::Delete(_, true) => Ok(Reply::Done),
        Request::Put(key, body, 0) => {
            assert_eq!(key, format!("{CATALOG}/ingress.zone.example").as_bytes());
            assert_eq!(
                serde_json::from_slice::<SrvRecord>(&body).unwrap().host,
                "ingress.zone.example"
            );
            Ok(Reply::Done)
        }
        unexpected => panic!("unexpected operation {unexpected:?}"),
    });
    let mut options = core_dns_options();
    options.push(domain_i_ps(["ingress.zone.example".into()].into()));
    let store = new_core_dns_after_dial(ready(Ok(etcd)), options).await.unwrap();
    store.put("catalog").await.unwrap();

    let invalid = new_core_dns(EtcdConfig::default(), core_dns_options())
        .await
        .err()
        .unwrap();
    assert!(invalid.to_string().contains("empty endpoints"));
    let refused = ready(Err(anyhow!("cluster unavailable")));
    let error = new_core_dns_after_dial(refused, core_dns_options())
        .await
        .err()
        .unwrap();
    assert_eq!(error.to_string(), "cluster unavailable");
}
