//! `internal::config::dns`: the key layout (`msgPath`/`msgUnPath`), the record type and the error types. The key
//! layout is the CoreDNS/SkyDNS data contract: records written by one release must be found by the next.
use s3lite_time::Timestamp;
use s3lite_etcd::internal::config::dns::{self, SrvRecord};

#[test]
fn msg_path_reverses_the_labels_below_the_prefix() {
    assert_eq!(
        dns::msg_path("bucket.example.com.", "/skydns"),
        "/skydns/com/example/bucket"
    );
    assert_eq!(
        dns::msg_path("bucket.example.com", "/skydns"),
        "/skydns/com/example/bucket",
        "the trailing dot is optional"
    );
    assert_eq!(dns::msg_path("example.com.", "/skydns"), "/skydns/com/example");
}

#[test]
fn msg_path_accepts_a_prefix_with_or_without_slashes_and_an_empty_one() {
    assert_eq!(dns::msg_path("b.example.com.", "skydns"), "/skydns/com/example/b");
    assert_eq!(dns::msg_path("b.example.com.", "/skydns/"), "/skydns/com/example/b");
    assert_eq!(dns::msg_path("b.example.com.", "/a/b"), "/a/b/com/example/b");
    assert_eq!(dns::msg_path("b.example.com.", ""), "/com/example/b");
}

#[test]
fn msg_path_of_the_empty_name_is_the_prefix_itself() {
    assert_eq!(dns::msg_path("", "/skydns"), "/skydns");
    assert_eq!(dns::msg_path(".", "/skydns"), "/skydns");
}

#[test]
fn msg_path_keeps_an_escaped_dot_inside_one_label() {
    assert_eq!(dns::msg_path("a\\.b.example.", "/skydns"), "/skydns/example/a\\.b");
}

#[test]
fn msg_path_cleans_dot_segments_lexically() {
    // path.Join semantics: a label of ".." climbs one level
    assert_eq!(
        dns::msg_path("x...example.", "/skydns"),
        "/skydns/example/x",
        "empty labels vanish"
    );
}

#[test]
fn msg_un_path_is_the_inverse_for_bucket_keys() {
    assert_eq!(dns::msg_un_path("/com/example/bucket"), "bucket.example.com");
    assert_eq!(dns::msg_un_path("com/example/bucket/"), "bucket.example.com");
    assert_eq!(dns::msg_un_path("/"), "");
    assert_eq!(dns::msg_un_path(""), "");
    let name = "bucket.example.com";
    let key = dns::msg_path(&format!("{name}."), "");
    assert_eq!(dns::msg_un_path(&key), name);
}

#[test]
fn the_constants_keep_their_documented_values() {
    assert_eq!(dns::DEFAULT_TTL, 30);
    assert_eq!(dns::ETCD_PATH_SEPARATOR, "/");
    assert_eq!(dns::DnsError::NoEntriesFound.to_string(), "No entries found for this key");
    assert_eq!(dns::DnsError::DomainMissing.to_string(), "domain is missing");
    assert_eq!(dns::DnsError::NotImplemented.to_string(), "The method is not implemented");
    assert_eq!(dns::DEFAULT_OPERATOR_CONTEXT_TIMEOUT.as_secs(), 10);
}

#[test]
fn a_core_dns_message_is_the_skydns_json_record() {
    let message = dns::new_core_dns_msg("10.0.0.1", "9000", 30, Timestamp::now()).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&message).unwrap();
    assert_eq!(json["host"], "10.0.0.1");
    assert_eq!(json["port"], 9000, "the port is a JSON number, not a string");
    assert_eq!(json["ttl"], 30);
    assert!(json["creationDate"].is_string());
    for omitted in ["priority", "weight", "text", "mail", "targetstrip", "group", "Key"] {
        assert!(json.get(omitted).is_none(), "{omitted} must be omitted when empty");
    }
}

#[test]
fn a_core_dns_message_needs_a_numeric_port() {
    assert!(dns::new_core_dns_msg("10.0.0.1", "http", 30, Timestamp::now()).is_err());
    assert!(dns::new_core_dns_msg("10.0.0.1", "", 30, Timestamp::now()).is_err());
}

#[test]
fn an_srv_record_round_trips_and_never_serialises_its_key() {
    let json = concat!(
        r#"{"host":"h","port":80,"priority":2,"weight":3,"text":"t","mail":true,"ttl":9,"#,
        r#""creationDate":"2020-01-02T03:04:05Z","targetstrip":1,"group":"g"}"#
    );
    let record: SrvRecord = serde_json::from_str(json).unwrap();
    assert_eq!(
        (record.host.as_str(), record.priority, record.weight, record.text.as_str(), record.mail, record.ttl),
        ("h", 2, 3, "t", true, 9)
    );
    assert_eq!((record.target_strip, record.group.as_str()), (1, "g"));
    assert_eq!(record.port.as_ref().unwrap().as_i64(), Some(80));
    let mut keyed = record;
    keyed.key = "ignored".into();
    let back: serde_json::Value = serde_json::to_value(&keyed).unwrap();
    assert!(back.get("Key").is_none() && back.get("key").is_none());
    assert_eq!(back["host"], "h");
    assert_eq!(back["creationDate"], "2020-01-02T03:04:05Z");
}

#[test]
fn an_srv_record_tolerates_missing_fields() {
    let record: SrvRecord = serde_json::from_str("{}").unwrap();
    assert_eq!((record.host.as_str(), record.ttl, record.priority), ("", 0, 0));
    assert!(record.port.is_none());
    assert!(serde_json::from_str::<SrvRecord>("\"x\"").is_err());
    assert!(
        serde_json::from_str::<SrvRecord>("{\"ttl\":-1}").is_err(),
        "a negative TTL does not fit u32"
    );
}

#[test]
fn the_error_types_read_like_the_reference_ones() {
    let error = dns::Error {
        bucket: "b".into(),
        err: anyhow::anyhow!("boom"),
    };
    assert_eq!(error.to_string(), "dns related error: boom");
    let err_bucket_conflict = dns::ErrBucketConflict(dns::Error {
        bucket: "b".into(),
        err: anyhow::anyhow!("taken"),
    });
    assert_eq!(err_bucket_conflict.to_string(), "b bucket conflict error: taken");
    let i = dns::ErrInvalidBucketName(dns::Error {
        bucket: "b".into(),
        err: anyhow::anyhow!("bad"),
    });
    assert_eq!(i.to_string(), "b invalid bucket name error: bad");
}

#[test]
fn msg_path_cleans_the_path_like_the_reference_does() {
    assert_eq!(dns::msg_path("b.example.com.", "/a/./b/../c"), "/a/c/com/example/b");
    assert_eq!(dns::msg_path("b.example.com.", "../.."), "/com/example/b", "the root has no parent");
    assert_eq!(dns::msg_path("", ""), "/");
}

#[test]
fn msg_path_keeps_an_escaped_dot_inside_its_label() {
    assert_eq!(dns::msg_path(r"a\.", "/p"), r"/p/a\.", "an escaped trailing dot is no root label");
    assert_eq!(dns::msg_path(r"a\.b.example.", "/p"), r"/p/example/a\.b");
}

