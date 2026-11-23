//! CORS, versioning and default encryption: document corner cases and the remaining branches of their matchers.
use super::common::s3_doc;
use http::HeaderMap;
use s3lite_bucket_rules::domain::bucket_rules::{cors, versioning};
use anyhow::anyhow;
use s3lite_bucket_rules::internal::bucket::encryption::{
    Algorithm, ApplyOptions, BucketSSEConfig, parse_bucket_sse_config,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

fn cors_document(body: &str) -> anyhow::Result<cors::Config> {
    cors::parse_bucket_cors_config(s3_doc("CORSConfiguration", body).as_bytes())
}

fn cors_rule(parts: &str) -> String {
    format!("<CORSRule><AllowedOrigin>https://a.example</AllowedOrigin><AllowedMethod>GET</AllowedMethod>{parts}</CORSRule>")
}

#[test]
fn a_cors_document_may_use_every_kind_of_xml_token() {
    let body = "<!-- one --><CORSRule><!-- two --><?pi x?><ID><![CDATA[web]]></ID>\
                <AllowedOrigin>https://a.example?q=1&amp;b=2</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule>";
    let document = format!(
        "<?xml version=\"1.0\"?><CORSConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{body}</CORSConfiguration><!-- end --><?pi y?>  "
    );
    let config = cors::parse_bucket_cors_config(document.as_bytes()).expect("a well-formed document");
    assert_eq!(config.cors_rules[0].id, "web");
    assert_eq!(config.cors_rules[0].allowed_origins, vec!["https://a.example?q=1&b=2"]);
}

#[test]
fn malformed_cors_documents_are_refused() {
    let cases: Vec<(String, &str)> = vec![
        (String::new(), "EOF"),
        ("<Other/>".to_string(), "expected element type <CORSConfiguration> but have <Other>"),
        ("<Other><CORSRule/></Other>".to_string(), "expected element type <CORSConfiguration> but have <Other>"),
        (s3_doc("CORSConfiguration", "stray"), "unexpected character data in CORSConfiguration"),
        (s3_doc("CORSConfiguration", "<Bogus/>"), "unexpected element <Bogus> in CORSConfiguration"),
        (s3_doc("CORSConfiguration", &cors_rule("<Bogus/>")), "unexpected element <Bogus> in CORSRule"),
        (s3_doc("CORSConfiguration", &cors_rule("stray")), "unexpected character data in CORSRule"),
        (s3_doc("CORSConfiguration", &cors_rule("<ID>a</ID><ID>b</ID>")), "duplicate ID element"),
        (
            s3_doc("CORSConfiguration", &cors_rule("<MaxAgeSeconds>1</MaxAgeSeconds><MaxAgeSeconds>2</MaxAgeSeconds>")),
            "duplicate MaxAgeSeconds element",
        ),
        (s3_doc("CORSConfiguration", &cors_rule("<MaxAgeSeconds>soon</MaxAgeSeconds>")), "invalid MaxAgeSeconds value"),
        (s3_doc("CORSConfiguration", &cors_rule("<MaxAgeSeconds>3000000000</MaxAgeSeconds>")), "invalid MaxAgeSeconds value"),
        (s3_doc("CORSConfiguration", &cors_rule("<ID><x/></ID>")), "element <ID> must not contain child element <x>"),
        (s3_doc("CORSConfiguration", &cors_rule("<ID>&bogus;</ID>")), "bogus"),
        ("<CORSConfiguration><CORSRule>".to_string(), "unexpected EOF"),
        (format!("{}<Extra/>", s3_doc("CORSConfiguration", &cors_rule(""))), "unexpected XML content after CORSConfiguration"),
        (format!("{}trailing", s3_doc("CORSConfiguration", &cors_rule(""))), "unexpected XML content after CORSConfiguration"),
    ];
    for (document, needle) in cases {
        let error = cors::parse_bucket_cors_config(document.as_bytes()).expect_err(&document);
        assert!(error.to_string().contains(needle), "{document}: {error}");
    }
}

#[test]
fn an_empty_cors_configuration_parses_but_is_not_valid() {
    let config = cors::parse_bucket_cors_config(&b"<CORSConfiguration/>"[..]).expect("an empty root element");
    assert!(config.cors_rules.is_empty());
    let error = config.ensure_valid().expect_err("a configuration needs a rule");
    assert!(error.to_string().contains("at least one rule"), "{error}");
}

#[test]
fn cors_limits_hold_for_configurations_built_in_code() {
    let rule = |max_age: i64| cors::Rule {
        allowed_origins: vec!["*".into()],
        allowed_methods: vec!["GET".into()],
        max_age_seconds: max_age,
        ..Default::default()
    };
    let valid = |max_age: i64| cors::Config { cors_rules: vec![rule(max_age)], ..Default::default() }.ensure_valid();
    valid(0).expect("zero");
    valid((1 << 31) - 1).expect("the largest S3 integer");
    assert!(valid(1 << 31).expect_err("one more").to_string().contains("exceeds the maximum S3 integer value"));
    assert!(valid(-1).expect_err("negative").to_string().contains("must not be negative"));
    let too_many = cors::Config { cors_rules: vec![rule(0); 101], ..Default::default() };
    assert!(too_many.ensure_valid().expect_err("101 rules").to_string().contains("maximum number of rules"));
}

#[test]
fn cors_rules_are_found_by_origin_then_method_and_preflight_by_headers_too() {
    let strict = "<CORSRule><AllowedOrigin>https://a.example</AllowedOrigin><AllowedMethod>GET</AllowedMethod><ID>get</ID></CORSRule>";
    let permissive = "<CORSRule><AllowedOrigin>https://a.example</AllowedOrigin><AllowedMethod>PUT</AllowedMethod><ID>put</ID>\
                      <AllowedHeader>*</AllowedHeader></CORSRule>";
    let config = cors_document(&format!("{strict}{permissive}")).expect("parse");
    let (rule, origin, headers, age, ok) = config.match_preflight("https://a.example", "PUT", &["x-any".to_string()]);
    assert!(ok && rule.expect("a rule").id == "put" && origin == "https://a.example" && headers.is_some() && age.is_none());
    let (rule, origin, headers, age, ok) = config.match_preflight("https://elsewhere.example", "GET", &[]);
    assert!(rule.is_none() && origin.is_empty() && headers.is_none() && age.is_none() && !ok);
    let (rule, _, _, _, ok) = config.match_preflight("https://a.example", "DELETE", &[]);
    assert!(rule.is_none() && !ok, "no rule allows the method");
    let (rule, _, _, _, ok) = config.match_preflight("https://a.example", "GET", &["x-any".to_string()]);
    assert!(rule.is_none() && !ok, "the matching rule allows no header");
    let timed = cors::Config {
        cors_rules: vec![cors::Rule {
            allowed_origins: vec!["*".into()],
            allowed_methods: vec!["GET".into()],
            max_age_seconds: 5,
            max_age_seconds_set: false,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(timed.match_preflight("https://a.example", "GET", &[]).3, Some(5), "a value counts even when it was not written");
}

#[test]
fn single_wildcards_match_prefix_and_suffix() {
    assert!(cors::match_single_wildcard("https://*.example", "https://a.example"));
    assert!(!cors::match_single_wildcard("https://*.example", "https://example"), "prefix and suffix may not overlap");
    assert!(cors::match_single_wildcard("exact", "exact") && !cors::match_single_wildcard("exact", "other"));
}

fn versioned(status: &str, exclude_folders: bool, prefixes: &[&str]) -> versioning::Versioning {
    versioning::Versioning {
        status: status.into(),
        exclude_folders,
        excluded_prefixes: prefixes.iter().map(|prefix| versioning::ExcludedPrefix { prefix: prefix.to_string() }).collect(),
        ..Default::default()
    }
}

#[test]
fn versioning_answers_per_prefix_for_every_status() {
    let unset = versioned("", false, &[]);
    assert!(!unset.prefix_enabled("a") && !unset.prefix_suspended("a") && !unset.versioned("a"));
    let enabled = versioned(versioning::ENABLED, false, &[]);
    assert!(enabled.prefix_enabled("") && !enabled.prefix_suspended(""), "the bucket root is never suspended by a prefix rule");
    let folders = versioned(versioning::ENABLED, true, &["tmp/"]);
    assert!(folders.prefix_enabled("data/file") && !folders.prefix_suspended("data/file"));
    assert!(folders.prefix_suspended("tmp/file") && !folders.prefix_enabled("tmp/file"));
    assert!(folders.prefix_suspended("any/dir/") && !folders.prefix_enabled("any/dir/"));
    let suspended = versioned(versioning::SUSPENDED, false, &[]);
    assert!(suspended.prefix_suspended("") && suspended.suspended() && suspended.versioned(""));
}

#[test]
fn versioning_errors_keep_their_message_when_copied() {
    let error = versioning::errorf("boom".to_string());
    let typed = error.downcast_ref::<versioning::Error>().expect("typed");
    assert_eq!(typed.clone().to_string(), "boom");
    let empty = versioning::Error { err: None };
    assert_eq!(empty.clone().to_string(), "versioning: cause <nil>");
}

fn sse(body: &str) -> anyhow::Result<BucketSSEConfig> {
    parse_bucket_sse_config(body.as_bytes())
}

#[test]
fn a_kms_key_may_not_start_or_end_with_a_space() {
    for key in [" k", "k ", " "] {
        let body = format!(
            "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm>\
             <KMSMasterKeyID>{key}</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"
        );
        let error = sse(&body).expect_err(key);
        assert!(error.to_string().contains("unsupported characters"), "{key:?}: {error}");
    }
}

#[test]
fn the_namespace_is_filled_in_and_a_missing_algorithm_applies_nothing() {
    let body = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault></ApplyServerSideEncryptionByDefault></Rule>\
                </ServerSideEncryptionConfiguration>";
    let config = sse(body).expect("a rule without an algorithm is not refused");
    assert_eq!(config.xmlns, "http://s3.amazonaws.com/doc/2006-03-01/");
    assert!(config.algo() == "");
    let mut headers = HeaderMap::new();
    BucketSSEConfig::apply(Some(&config), &mut headers, ApplyOptions::default());
    assert!(headers.is_empty());
}

#[test]
fn a_key_id_that_is_no_header_value_is_left_out() {
    let body = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm>\
                <KMSMasterKeyID>k&#10;2</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
    let config = sse(body).expect("parse");
    let mut headers = HeaderMap::new();
    BucketSSEConfig::apply(Some(&config), &mut headers, ApplyOptions::default());
    assert_eq!(headers.len(), 1, "only the algorithm header: {headers:?}");
}

#[test]
fn an_empty_configuration_has_no_algorithm_and_no_key() {
    let empty = BucketSSEConfig::default();
    assert_eq!((empty.algo().string(), empty.key_id().as_str()), ("", ""));
    assert!(empty.algo() == "" && Algorithm("AES256".into()) == "AES256");
}

#[test]
fn cors_text_fields_may_not_contain_elements() {
    for field in ["ID", "AllowedHeader", "AllowedMethod", "AllowedOrigin", "ExposeHeader", "MaxAgeSeconds"] {
        let body = format!("<CORSRule><{field}><x/></{field}></CORSRule>");
        let error = cors_document(&body).expect_err(field);
        assert!(error.to_string().contains(&format!("element <{field}> must not contain child element <x>")), "{field}: {error}");
    }
}

#[test]
fn cors_documents_with_broken_markup_are_refused_wherever_it_breaks() {
    let rule = cors_rule("");
    let cases = [
        "</x>".to_string(),
        format!("<CORSConfiguration>{rule}</CORSConfiguration></x>"),
        format!("<CORSConfiguration>{rule}</Other>"),
        "<CORSConfiguration><CORSRule></CORSConfiguration>".to_string(),
    ];
    for document in cases {
        assert!(cors::parse_bucket_cors_config(document.as_bytes()).is_err(), "{document}");
    }
}

#[test]
fn an_algorithm_element_must_hold_text() {
    let body = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm><x/></SSEAlgorithm>                </ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
    assert!(sse(body).is_err());
}
