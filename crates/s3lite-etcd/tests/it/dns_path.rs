//! `internal::config::dns`: the key layout (`msgPath`/`msgUnPath`), the record type and the error types. The key
//! layout is the CoreDNS/SkyDNS data contract: records written by one release must be found by the next.
use s3lite_time::Timestamp;
use s3lite_etcd::internal::config::dns::{self, SrvRecord};

#[test]
fn msg_path_reverses_the_labels_below_the_prefix() {
    assert_eq!(
        dns::msgPath("bucket.example.com.", "/skydns"),
        "/skydns/com/example/bucket"
    );
    assert_eq!(
        dns::msgPath("bucket.example.com", "/skydns"),
        "/skydns/com/example/bucket",
        "the trailing dot is optional"
    );
    assert_eq!(dns::msgPath("example.com.", "/skydns"), "/skydns/com/example");
}

#[test]
fn msg_path_accepts_a_prefix_with_or_without_slashes_and_an_empty_one() {
    assert_eq!(dns::msgPath("b.example.com.", "skydns"), "/skydns/com/example/b");
    assert_eq!(dns::msgPath("b.example.com.", "/skydns/"), "/skydns/com/example/b");
    assert_eq!(dns::msgPath("b.example.com.", "/a/b"), "/a/b/com/example/b");
    assert_eq!(dns::msgPath("b.example.com.", ""), "/com/example/b");
}

#[test]
fn msg_path_of_the_empty_name_is_the_prefix_itself() {
    assert_eq!(dns::msgPath("", "/skydns"), "/skydns");
    assert_eq!(dns::msgPath(".", "/skydns"), "/skydns");
}

#[test]
fn msg_path_keeps_an_escaped_dot_inside_one_label() {
    assert_eq!(dns::msgPath("a\\.b.example.", "/skydns"), "/skydns/example/a\\.b");
}

#[test]
fn msg_path_cleans_dot_segments_lexically() {
    // path.Join semantics: a label of ".." climbs one level
    assert_eq!(
        dns::msgPath("x...example.", "/skydns"),
        "/skydns/example/x",
        "empty labels vanish"
    );
}

#[test]
fn msg_un_path_is_the_inverse_for_bucket_keys() {
    assert_eq!(dns::msgUnPath("/com/example/bucket"), "bucket.example.com");
    assert_eq!(dns::msgUnPath("com/example/bucket/"), "bucket.example.com");
    assert_eq!(dns::msgUnPath("/"), "");
    assert_eq!(dns::msgUnPath(""), "");
    let name = "bucket.example.com";
    let key = dns::msgPath(&format!("{name}."), "");
    assert_eq!(dns::msgUnPath(&key), name);
}

#[test]
fn dns_join_builds_a_fully_qualified_name() {
    assert_eq!(dns::dnsJoin(&[]), "");
    assert_eq!(dns::dnsJoin(&["a", "b"]), "a.b.");
    assert_eq!(dns::dnsJoin(&["a", "b", "."]), "a.b.");
    assert_eq!(
        dns::dnsJoin(&["a."]),
        "a.",
        "an already rooted name is not rooted twice"
    );
    assert_eq!(dns::dnsJoin(&["."]), ".");
}

#[test]
fn the_constants_keep_their_documented_values() {
    assert_eq!(dns::defaultTTL, 30);
    assert_eq!(dns::defaultContextTimeout.as_secs(), 300);
    assert_eq!(dns::etcdPathSeparator, "/");
    assert_eq!(dns::DnsError::NoEntriesFound.to_string(), "No entries found for this key");
    assert_eq!(dns::DnsError::DomainMissing.to_string(), "domain is missing");
    assert_eq!(dns::DnsError::NotImplemented.to_string(), "The method is not implemented");
    assert_eq!(dns::defaultOperatorContextTimeout.as_secs(), 10);
}

#[test]
fn a_core_dns_message_is_the_skydns_json_record() {
    let msg = dns::newCoreDNSMsg("10.0.0.1", "9000", 30, Timestamp::now()).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&msg).unwrap();
    assert_eq!(v["host"], "10.0.0.1");
    assert_eq!(v["port"], 9000, "the port is a JSON number, not a string");
    assert_eq!(v["ttl"], 30);
    assert!(v["creationDate"].is_string());
    for omitted in ["priority", "weight", "text", "mail", "targetstrip", "group", "Key"] {
        assert!(v.get(omitted).is_none(), "{omitted} must be omitted when empty");
    }
}

#[test]
fn a_core_dns_message_needs_a_numeric_port() {
    assert!(dns::newCoreDNSMsg("10.0.0.1", "http", 30, Timestamp::now()).is_err());
    assert!(dns::newCoreDNSMsg("10.0.0.1", "", 30, Timestamp::now()).is_err());
}

#[test]
fn an_srv_record_round_trips_and_never_serialises_its_key() {
    let json = concat!(
        r#"{"host":"h","port":80,"priority":2,"weight":3,"text":"t","mail":true,"ttl":9,"#,
        r#""creationDate":"2020-01-02T03:04:05Z","targetstrip":1,"group":"g"}"#
    );
    let r: SrvRecord = serde_json::from_str(json).unwrap();
    assert_eq!(
        (r.Host.as_str(), r.Priority, r.Weight, r.Text.as_str(), r.Mail, r.TTL),
        ("h", 2, 3, "t", true, 9)
    );
    assert_eq!((r.TargetStrip, r.Group.as_str()), (1, "g"));
    assert_eq!(r.Port.as_ref().unwrap().as_i64(), Some(80));
    let mut keyed = r.clone();
    keyed.Key = "ignored".into();
    let back: serde_json::Value = serde_json::to_value(&keyed).unwrap();
    assert!(back.get("Key").is_none() && back.get("key").is_none());
    assert_eq!(back["host"], "h");
    assert_eq!(back["creationDate"], "2020-01-02T03:04:05Z");
}

#[test]
fn an_srv_record_tolerates_missing_fields() {
    let r: SrvRecord = serde_json::from_str("{}").unwrap();
    assert_eq!((r.Host.as_str(), r.TTL, r.Priority), ("", 0, 0));
    assert!(r.Port.is_none());
    assert!(serde_json::from_str::<SrvRecord>("\"x\"").is_err());
    assert!(
        serde_json::from_str::<SrvRecord>("{\"ttl\":-1}").is_err(),
        "a negative TTL does not fit u32"
    );
}

#[test]
fn the_error_types_read_like_the_go_ones() {
    let e = dns::Error {
        Bucket: "b".into(),
        Err: anyhow::anyhow!("boom"),
    };
    assert_eq!(e.to_string(), "dns related error: boom");
    let c = dns::ErrBucketConflict(dns::Error {
        Bucket: "b".into(),
        Err: anyhow::anyhow!("taken"),
    });
    assert_eq!(c.to_string(), "b bucket conflict error: taken");
    let i = dns::ErrInvalidBucketName(dns::Error {
        Bucket: "b".into(),
        Err: anyhow::anyhow!("bad"),
    });
    assert_eq!(i.to_string(), "b invalid bucket name error: bad");
}
