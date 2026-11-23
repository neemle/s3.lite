//! The helper packages and the small data types: XML tree, endpoint helpers, replication rules.
use crate::pkg::replication::{And, Config, DISABLED, ENABLED, Error, Filter, MetricName, Rule, RuleSpec, Tag};
use base64::Engine as _;
use crate::pkg::s3utils::{
    check_valid_object_name, check_valid_object_name_prefix, get_region_from_url,
    is_amazon_endpoint, is_google_endpoint, is_virtual_host_supported, sum_md5_base64,
    sum_sha256_hex,
};
use crate::xml;

#[test]
fn xml_trees_navigate_decode_and_report_errors() {
    let root = xml::parse(b"<a xmlns=\"urn:x\"><b>1</b><b>2</b><c><![CDATA[<raw>]]></c><d>&amp;&lt;&#65;&#x42;</d><e/></a>").unwrap();
    assert_eq!(root.name, "a");
    assert_eq!(root.all("b").map(|node| node.text.as_str()).collect::<Vec<_>>(), ["1", "2"]);
    assert_eq!((root.text_of("b"), root.text_of("c"), root.text_of("d"), root.text_of("missing")), ("1".to_string(), "<raw>".to_string(), "&<AB".to_string(), String::new()));
    assert!(root.has("e") && !root.has("f"));
    assert!(root.child("e").unwrap().children.is_empty());
    assert!(xml::parse(b"<a><b></a>").unwrap_err().contains("XML syntax error"));
    assert!(xml::parse(b"<a>&bogus;</a>").unwrap_err().contains("XML text error"));
    assert_eq!(xml::parse(b"").unwrap_err(), "EOF");
    assert_eq!(xml::parse(b"text only").unwrap_err(), "EOF");
    // a reference outside of any element has nowhere to go
    assert_eq!(xml::parse(b"&amp;<a/>").unwrap().name, "a");
    assert_eq!(xml::escape("a&b<c>d\"e'f\tg\nh\ri"), "a&amp;b&lt;c&gt;d&#34;e&#39;f&#x9;g&#xA;h&#xD;i");
    assert_eq!(xml::el("k", "<v>"), "<k>&lt;v&gt;</k>");
}

#[test]
fn regions_are_read_from_amazon_endpoint_names() {
    for (host, region) in [
        ("s3.amazonaws.com", "us-east-1"),
        ("s3-external-1.amazonaws.com", "us-east-1"),
        ("s3.dualstack.amazonaws.com", "us-east-1"),
        ("s3.eu-west-1.amazonaws.com:443", "eu-west-1"),
        ("s3-eu-west-2.amazonaws.com", "eu-west-2"),
        ("s3.dualstack.us-west-2.amazonaws.com", "us-west-2"),
        ("s3.cn-north-1.amazonaws.com.cn", "cn-north-1"),
        ("play.example.com", ""),
        ("my-elb-123.us-east-1.elb.amazonaws.com", ""),
        ("x.elb.cn-north-1.amazonaws.com.cn", ""),
        ("", ""),
    ] {
        assert_eq!(get_region_from_url(host), region, "{host}");
    }
    assert!(is_amazon_endpoint("s3.amazonaws.com:443") && is_amazon_endpoint("s3-external-1.amazonaws.com") && is_amazon_endpoint("s3.cn-north-1.amazonaws.com.cn:443") && is_amazon_endpoint("s3.eu-west-1.amazonaws.com") && is_amazon_endpoint("s3.cn-north-1.amazonaws.com.cn") && is_amazon_endpoint("s3.cn-northwest-1.amazonaws.com.cn"));
    assert!(!is_amazon_endpoint("play.example.com") && !is_amazon_endpoint("example.com:9000"));
    assert!(is_google_endpoint("storage.googleapis.com:443") && !is_google_endpoint("s3.amazonaws.com"));
    // virtual host style: Amazon and Google, and over TLS only for names without dots
    assert!(is_virtual_host_supported(false, "s3.amazonaws.com", "my.bucket"));
    assert!(!is_virtual_host_supported(true, "s3.amazonaws.com", "my.bucket"));
    assert!(is_virtual_host_supported(true, "storage.googleapis.com", "bucket"));
    assert!(!is_virtual_host_supported(false, "play.example.com:9000", "bucket"));
}

#[test]
fn object_names_and_digests() {
    assert!(check_valid_object_name("dir/object").is_ok());
    assert_eq!(check_valid_object_name("  ").unwrap_err().to_string(), "Object name cannot be empty");
    assert!(check_valid_object_name_prefix("").is_ok());
    let long = "k".repeat(1025);
    assert_eq!(check_valid_object_name_prefix(&long).unwrap_err().to_string(), "Object name cannot be longer than 1024 characters");
    assert!(check_valid_object_name(&long).is_err());
    assert_eq!(sum_md5_base64(b"abc"), "kAFQmDzST7DWlj99KOF/cg==");
    assert_eq!(sum_sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

fn spec(id: &str, priority: i32, destination: &str) -> RuleSpec {
    RuleSpec { id: id.into(), priority, destination_arn: destination.into() }
}

#[test]
fn replication_rules_are_added_edited_and_removed() {
    let mut config = Config::default();
    config.add_rule(&spec("one", 10, "arn:one")).unwrap();
    config.add_rule(&spec("two", 20, "arn:two")).unwrap();
    assert_eq!(config.rules.len(), 2);
    let rule = &config.rules[0];
    assert_eq!((rule.id.as_str(), rule.priority, rule.status.as_str(), rule.destination.bucket.as_str()), ("one", 10, ENABLED, "arn:one"));
    assert_eq!(
        [&rule.delete_marker_replication.status, &rule.delete_replication.status, &rule.existing_object_replication.status, &rule.source_selection_criteria.replica_modifications.status],
        [ENABLED, ENABLED, ENABLED, ENABLED]
    );
    // neither the ID nor the priority of another rule may be taken
    assert_eq!(config.add_rule(&spec("one", 30, "arn")).unwrap_err().to_string(), "a rule exists with this ID");
    assert_eq!(config.add_rule(&spec("three", 20, "arn")).unwrap_err().to_string(), "a rule exists with this priority");
    // editing keeps the filter and the storage class of the rule
    config.rules[0].filter.prefix = "logs/".into();
    config.rules[0].destination.storage_class = "COLD".into();
    config.rules[0].status = DISABLED.into();
    config.edit_rule(&spec("one", 15, "arn:other")).unwrap();
    let rule = &config.rules[0];
    assert_eq!((rule.priority, rule.status.as_str(), rule.destination.bucket.as_str(), rule.filter.prefix.as_str(), rule.destination.storage_class.as_str()), (15, ENABLED, "arn:other", "logs/", "COLD"));
    config.edit_rule(&spec("one", 15, "arn:other")).unwrap();
    assert_eq!(config.edit_rule(&spec("one", 20, "arn")).unwrap_err().to_string(), "a rule exists with this priority");
    assert_eq!(config.edit_rule(&spec("absent", 99, "arn")).unwrap_err().to_string(), "rule with ID absent not found in replication configuration");
    config.remove_rule("one").unwrap();
    assert_eq!(config.rules.iter().map(|rule| rule.id.as_str()).collect::<Vec<_>>(), ["two"]);
    assert_eq!(config.remove_rule("one").unwrap_err().to_string(), "rule with given ID not found");
}

#[test]
fn replication_configurations_round_trip_through_xml() {
    let mut config = Config { role: "arn:role".into(), ..Default::default() };
    config.add_rule(&spec("site-repl-1", 10, "arn:aws:s3:::target")).unwrap();
    config.rules[0].filter = Filter { prefix: String::new(), and: And { prefix: "p/".into(), tags: vec![Tag { key: "k".into(), value: "v".into() }] }, tag: Tag::default() };
    let xml = quick_xml::se::to_string(&config).unwrap();
    assert!(xml.contains("<ID>site-repl-1</ID>") && xml.contains("<Priority>10</Priority>") && xml.contains("<Role>arn:role</Role>"));
    assert!(xml.contains("<And><Prefix>p/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And>"));
    assert!(!xml.contains("<Prefix></Prefix>"), "an empty prefix is left out");
    let parsed: Config = quick_xml::de::from_str(&xml).unwrap();
    assert_eq!(parsed, config);
    // a rule with a single tag filter and one without any filter
    let mut single = Config::default();
    single.add_rule(&spec("t", 1, "arn")).unwrap();
    single.rules[0].filter.tag = Tag { key: "only".into(), value: "one".into() };
    let xml = quick_xml::se::to_string(&single).unwrap();
    assert!(xml.contains("<Tag><Key>only</Key><Value>one</Value></Tag>") && !xml.contains("<And>"));
    assert_eq!(quick_xml::de::from_str::<Config>(&xml).unwrap(), single);
    let bare = quick_xml::se::to_string(&Config { rules: vec![Rule::default()], ..Default::default() }).unwrap();
    assert!(!bare.contains("<And>") && !bare.contains("<Tag>") && !bare.contains("<ID>"));
}

#[test]
fn replication_errors_and_metric_names_print_their_text() {
    for name in [MetricName::from("Total".to_string()), MetricName::from("Total"), MetricName::from(&"Total".to_string())] {
        assert_eq!((name.to_string(), name.0.as_str()), ("Total".to_string(), "Total"));
    }
    let error = Error::new("broken");
    assert_eq!((error.to_string(), format!("{error:?}")), ("broken".to_string(), "Error(\"broken\")".to_string()));
}
