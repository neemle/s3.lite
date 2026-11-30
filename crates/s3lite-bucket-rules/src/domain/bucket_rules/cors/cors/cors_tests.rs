use super::*;
use std::io::{self, Read};

fn parse(input: &str) -> anyhow::Result<Config> {
    parse_bucket_cors_config(&mut input.as_bytes() as &mut dyn Read)
}

#[test]
fn cors_preflight_tries_later_rules_and_preserves_explicit_zero_max_age() {
    let xml = r#"<?xml version="1.0"?>
        <s3:CORSConfiguration xmlns:s3="urn:s3">
          <CORSRule><ID>read only</ID><AllowedOrigin>https://app.example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule>
          <CORSRule><ID>uploads</ID><AllowedOrigin>https://*.example.com</AllowedOrigin><AllowedMethod>PUT</AllowedMethod></CORSRule>
          <CORSRule><ID>basic</ID><AllowedOrigin>https://app.example.com</AllowedOrigin><AllowedMethod>PUT</AllowedMethod><AllowedHeader>content-type</AllowedHeader></CORSRule>
          <CORSRule><!-- Browser clients --><ID>upload &amp; preview</ID><AllowedOrigin><![CDATA[https://*.example.com]]></AllowedOrigin><AllowedMethod>PUT</AllowedMethod><AllowedHeader>X-Amz-*</AllowedHeader><AllowedHeader>content-type</AllowedHeader><ExposeHeader>ETag</ExposeHeader><MaxAgeSeconds> 0 </MaxAgeSeconds></CORSRule>
        </s3:CORSConfiguration> <!-- end --> <?check status?>"#;
    let config = parse(xml).unwrap();
    assert_eq!(config.xml_name.local, "CORSConfiguration");
    config.ensure_valid().unwrap();
    let origin = "https://app.example.com";
    let (rule, pattern, matched) = config.match_rule(origin, "PUT");
    assert!(matched);
    assert_eq!(rule.unwrap().id, "uploads");
    assert_eq!(pattern, "https://*.example.com");
    let headers = ["   ".into(), " Content-Type ".into(), "x-AmZ-meta-project".into()];
    let (rule, pattern, allowed, max_age, matched) = config.match_preflight(origin, "PUT", &headers);
    let rule = rule.unwrap();
    assert_eq!(rule.id, "upload & preview");
    assert_eq!(rule.expose_headers, ["ETag"]);
    assert_eq!(pattern, "https://*.example.com");
    assert!(matched);
    assert_eq!(allowed.unwrap(), ["Content-Type", "x-AmZ-meta-project"]);
    assert_eq!(max_age, Some(0));
    assert_eq!(config.match_preflight(origin, "GET", &[]).3, None);
    assert!(!config.match_rule("https://outsider.org", "PUT").2);
    assert!(!config.match_preflight("https://outsider.org", "PUT", &[]).4);
    assert!(!config.match_preflight(origin, "PUT", &["authorization".into()]).4);
    let mut manual = rule.clone();
    manual.max_age_seconds = 300;
    manual.max_age_seconds_set = false;
    let configured = Config {
        cors_rules: vec![manual],
        ..Config::default()
    };
    assert_eq!(configured.match_preflight(origin, "PUT", &[]).3, Some(300));
    let encoded = quick_xml::se::to_string_with_root("CORSConfiguration", &config).unwrap();
    assert_eq!(parse(&encoded).unwrap().cors_rules[3].id, "upload & preview");
}

#[test]
fn cors_validation_checks_origin_method_header_and_integer_boundaries() {
    let valid = Rule {
        allowed_origins: vec!["https://*.example.com".into()],
        allowed_methods: ["GET", "HEAD", "POST", "PUT", "DELETE"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        allowed_headers: vec!["x-amz-*".into()],
        expose_headers: vec!["ETag".into()],
        max_age_seconds: i32::MAX.into(),
        id: "é".repeat(255),
        ..Default::default()
    };
    let multiple = |n| Config {
        cors_rules: vec![valid.clone(); n],
        ..Default::default()
    };
    assert!(multiple(100).ensure_valid().is_ok());
    assert!(
        multiple(101)
            .ensure_valid()
            .unwrap_err()
            .to_string()
            .contains("maximum number")
    );
    assert!(
        multiple(0)
            .ensure_valid()
            .unwrap_err()
            .to_string()
            .contains("at least one rule")
    );
    for (rule, expected) in [
        (
            Rule {
                id: "é".repeat(256),
                ..valid.clone()
            },
            "maximum length",
        ),
        (
            Rule {
                allowed_origins: vec![],
                ..valid.clone()
            },
            "at least one AllowedOrigin",
        ),
        (
            Rule {
                allowed_methods: vec![],
                ..valid.clone()
            },
            "at least one AllowedMethod",
        ),
        (
            Rule {
                allowed_origins: vec![String::new()],
                ..valid.clone()
            },
            "AllowedOrigin must not be empty",
        ),
        (
            Rule {
                allowed_origins: vec!["https://?.example.com".into()],
                ..valid.clone()
            },
            "wildcard '?'",
        ),
        (
            Rule {
                allowed_headers: vec!["*-amz-*".into()],
                ..valid.clone()
            },
            "at most one wildcard",
        ),
        (
            Rule {
                allowed_methods: vec!["PATCH".into()],
                ..valid.clone()
            },
            "unsupported method",
        ),
        (
            Rule {
                expose_headers: vec![String::new()],
                ..valid.clone()
            },
            "ExposeHeader must not be empty",
        ),
        (
            Rule {
                max_age_seconds: -1,
                ..valid.clone()
            },
            "must not be negative",
        ),
        (
            Rule {
                max_age_seconds: i64::from(i32::MAX) + 1,
                ..valid
            },
            "maximum S3 integer value",
        ),
    ] {
        let config = Config {
            cors_rules: vec![rule],
            ..Default::default()
        };
        let error = config.ensure_valid().unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
    assert!(match_single_wildcard("*", "https://app.example.com"));
    assert!(match_single_wildcard("https://*.com", "https://archive.com"));
    assert!(!match_single_wildcard("https://*.com", "https://archive.net"));
    assert!(!match_single_wildcard("https://*.com", "http://archive.com"));
    assert!(!match_single_wildcard("archive*archive", "archive"));
}

#[test]
fn cors_xml_rejects_unknown_duplicate_nested_and_trailing_content() {
    for (input, diagnostic) in [
        ("", "EOF"),
        ("<BucketCORS/>", "expected element type"),
        ("<BucketCORS></BucketCORS>", "expected element type"),
        (
            "<CORSConfiguration>text</CORSConfiguration>",
            "unexpected character data in CORSConfiguration",
        ),
        (
            "<CORSConfiguration><Unknown/></CORSConfiguration>",
            "unexpected element <Unknown> in CORSConfiguration",
        ),
        ("<CORSConfiguration/>second document", "unexpected XML content"),
        ("<CORSConfiguration/><Another/>", "unexpected XML content"),
        ("<CORSConfiguration><CORSRule>", "unexpected EOF"),
        ("<CORSConfiguration><CORSRule></CORSConfiguration>", "CORSRule"),
        ("<CORSConfiguration/><!-- unfinished", "comment"),
    ] {
        let error = parse(input).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{input}: {error}");
    }
    assert!(parse("<CORSConfiguration/>").unwrap().cors_rules.is_empty());
    for (rule, diagnostic) in [
        ("unexpected", "unexpected character data in CORSRule"),
        ("<Unknown/>", "unexpected element <Unknown> in CORSRule"),
        ("<ID>1</ID><ID>2</ID>", "duplicate ID element"),
        (
            "<MaxAgeSeconds>0</MaxAgeSeconds><MaxAgeSeconds>1</MaxAgeSeconds>",
            "duplicate MaxAgeSeconds element",
        ),
        ("<MaxAgeSeconds>2147483648</MaxAgeSeconds>", "invalid MaxAgeSeconds"),
        ("<AllowedOrigin>&undefined;</AllowedOrigin>", "undefined"),
    ] {
        let input = format!("<CORSConfiguration><CORSRule>{rule}</CORSRule></CORSConfiguration>");
        let error = parse(&input).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{input}: {error}");
    }
    for field in [
        "ID",
        "AllowedHeader",
        "AllowedMethod",
        "AllowedOrigin",
        "ExposeHeader",
        "MaxAgeSeconds",
    ] {
        let input = format!("<CORSConfiguration><CORSRule><{field}><Extra/></{field}></CORSRule></CORSConfiguration>");
        let message = format!("element <{field}> must not contain child element <Extra>");
        assert_eq!(parse(&input).unwrap_err().to_string(), message);
    }
    let deep = format!(
        "<CORSConfiguration>{}{}</CORSConfiguration>",
        "<Nested>".repeat(17),
        "</Nested>".repeat(17)
    );
    assert!(parse(&deep).unwrap_err().to_string().contains("nested deeper"));
}

#[test]
fn cors_prefers_an_io_error_when_the_xml_stream_cannot_be_read() {
    struct Unreadable;
    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("CORS document unavailable"))
        }
    }
    let error = parse_bucket_cors_config(&mut Unreadable as &mut dyn Read).unwrap_err();
    assert!(error.to_string().contains("CORS document unavailable"));
}
