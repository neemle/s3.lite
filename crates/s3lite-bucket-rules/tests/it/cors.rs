//! CORS configuration: AWS `CORSConfiguration` documents, validation limits and request matching.
use super::common::s3_doc;
use anyhow::anyhow;
use s3lite_bucket_rules::domain::bucket_rules::cors::{Config, match_single_wildcard, parse_bucket_cors_config};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

fn rule(origins: &[&str], methods: &[&str], extra: &str) -> String {
    let test_origins: String = origins.iter().map(|origin| format!("<AllowedOrigin>{origin}</AllowedOrigin>")).collect();
    let test_methods: String = methods.iter().map(|origin| format!("<AllowedMethod>{origin}</AllowedMethod>")).collect();
    format!("<CORSRule>{test_origins}{test_methods}{extra}</CORSRule>")
}

fn parse(body: &str) -> anyhow::Result<Config> {
    let cfg = parse_bucket_cors_config(s3_doc("CORSConfiguration", body).as_bytes())?;
    cfg.ensure_valid()?;
    Ok(cfg)
}

const FULL: &str = "<ID>web</ID><AllowedHeader>x-amz-*</AllowedHeader><AllowedHeader>Content-Type</AllowedHeader>\
    <ExposeHeader>ETag</ExposeHeader><MaxAgeSeconds>3000</MaxAgeSeconds>";

#[test]
fn an_aws_document_parses_into_rules() {
    let config = parse(&rule(&["https://example.com", "https://*.example.org"], &["GET", "PUT"], FULL)).unwrap();
    let cors_rule = &config.cors_rules[0];
    assert_eq!(cors_rule.id, "web");
    assert_eq!(cors_rule.allowed_origins, vec!["https://example.com", "https://*.example.org"]);
    assert_eq!(cors_rule.allowed_methods, vec!["GET", "PUT"]);
    assert_eq!((cors_rule.allowed_headers.len(), cors_rule.expose_headers.clone(), cors_rule.max_age_seconds), (2, vec!["ETag".to_string()], 3000));
}

#[test]
fn the_first_rule_with_matching_origin_and_method_wins() {
    let body = format!(
        "{}{}",
        rule(&["https://a.example"], &["GET"], "<ID>one</ID>"),
        rule(&["https://*.example"], &["GET", "DELETE"], "<ID>two</ID>")
    );
    let config = parse(&body).unwrap();
    let (matched_rule, origin, ok) = config.match_rule("https://a.example", "GET");
    assert!(ok && matched_rule.unwrap().id == "one" && origin == "https://a.example");
    let (matched_rule, origin, ok) = config.match_rule("https://b.example", "GET");
    assert!(ok && matched_rule.unwrap().id == "two" && origin == "https://*.example");
    let (matched_rule, _, ok) = config.match_rule("https://a.example", "DELETE");
    assert!(ok && matched_rule.unwrap().id == "two", "rule one does not allow DELETE, rule two matches the wildcard");
    assert!(!config.match_rule("https://other.test", "GET").2);
    assert!(!config.match_rule("https://a.example", "HEAD").2);
}

#[test]
fn preflight_requires_every_requested_header_to_be_allowed() {
    let strict = rule(&["https://a.example"], &["PUT"], "<ID>strict</ID><AllowedHeader>content-type</AllowedHeader>");
    let open = rule(
        &["https://a.example"],
        &["PUT"],
        "<ID>open</ID><AllowedHeader>*</AllowedHeader><MaxAgeSeconds>60</MaxAgeSeconds>",
    );
    let config = parse(&format!("{strict}{open}")).unwrap();
    let ask = |texts: &[&str]| {
        config.match_preflight("https://a.example", "PUT", &texts.iter().map(std::string::ToString::to_string).collect::<Vec<_>>())
    };
    let (matched_rule, _, allowed, age, ok) = ask(&["Content-Type"]);
    assert!(ok && matched_rule.unwrap().id == "strict" && allowed == Some(vec!["Content-Type".to_string()]) && age.is_none());
    let (matched_rule, _, allowed, age, ok) = ask(&["Content-Type", "X-Custom"]);
    assert!(ok && matched_rule.unwrap().id == "open", "the stricter earlier rule must not shadow the later one");
    assert_eq!((allowed.map(|headers| headers.len()), age), (Some(2), Some(60)));
    let (_, _, allowed, _, ok) = ask(&[]);
    assert!(ok && allowed.is_none(), "no request headers, nothing to echo");
}

#[test]
fn header_patterns_are_case_insensitive_with_one_wildcard() {
    let config = parse(&rule(&["*"], &["GET"], "<AllowedHeader>X-Amz-*</AllowedHeader>")).unwrap();
    let cors_rule = &config.cors_rules[0];
    let (allowed, ok) =
        cors_rule.filter_allowed_headers(&["x-amz-meta-a".to_string(), " X-AMZ-Date ".to_string(), String::new()]);
    assert!(ok);
    assert_eq!(allowed.unwrap(), vec!["x-amz-meta-a", "X-AMZ-Date"]);
    assert_eq!(cors_rule.filter_allowed_headers(&["authorization".to_string()]), (None, false));
}

#[test]
fn wildcard_matching_is_prefix_and_suffix() {
    for (pattern, value, want) in [
        ("*", "anything", true),
        ("https://*.example.com", "https://a.example.com", true),
        ("https://*.example.com", "https://example.com", false),
        ("a*b", "ab", true),
        ("a*b", "a", false),
        ("exact", "exact", true),
        ("exact", "exacto", false),
    ] {
        assert_eq!(match_single_wildcard(pattern, value), want, "{pattern} vs {value}");
    }
}

#[test]
fn validation_applies_the_s3_limits() {
    let method = "GET";
    let long_id = "x".repeat(256);
    let cases: Vec<(&str, String)> = vec![
        ("no rules", String::new()),
        ("no origin", rule(&[], &[method], "")),
        ("no method", rule(&["*"], &[], "")),
        ("bad method", rule(&["*"], &["PATCH"], "")),
        ("two origin wildcards", rule(&["https://*.*.example"], &[method], "")),
        ("question mark", rule(&["https://a?.example"], &[method], "")),
        ("empty origin", rule(&[""], &[method], "")),
        ("long id", rule(&["*"], &[method], &format!("<ID>{long_id}</ID>"))),
        ("negative age", rule(&["*"], &[method], "<MaxAgeSeconds>-1</MaxAgeSeconds>")),
        ("age not a number", rule(&["*"], &[method], "<MaxAgeSeconds>soon</MaxAgeSeconds>")),
        ("age over i32", rule(&["*"], &[method], "<MaxAgeSeconds>2147483648</MaxAgeSeconds>")),
        ("empty expose header", rule(&["*"], &[method], "<ExposeHeader></ExposeHeader>")),
        ("two header wildcards", rule(&["*"], &[method], "<AllowedHeader>a*b*c</AllowedHeader>")),
    ];
    for (name, body) in cases {
        assert!(parse(&body).is_err(), "{name} must be refused");
    }
    let hundred = rule(&["*"], &[method], "").repeat(100);
    assert_eq!(parse(&hundred).unwrap().cors_rules.len(), 100);
    assert!(parse(&rule(&["*"], &[method], "").repeat(101)).is_err(), "more than 100 rules");
}

#[test]
fn structurally_odd_documents_are_refused_while_parsing() {
    let ok = rule(&["*"], &["GET"], "");
    let cases = [
        ("wrong root", "<Other/>".to_string()),
        ("unknown element", format!("{ok}<Surprise/>")),
        ("text in the root", format!("{ok}stray")),
        ("unknown rule child", rule(&["*"], &["GET"], "<Bogus>1</Bogus>")),
        ("two ids", rule(&["*"], &["GET"], "<ID>a</ID><ID>b</ID>")),
        (
            "nested element in a value",
            "<CORSRule><AllowedOrigin><b/></AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule>".into(),
        ),
    ];
    for (name, body) in cases {
        let doc = if name == "wrong root" { body } else { s3_doc("CORSConfiguration", &body) };
        assert!(parse_bucket_cors_config(doc.as_bytes()).is_err(), "{name}");
    }
    assert!(parse_bucket_cors_config(&b""[..]).is_err(), "empty input");
    let trailing = format!("{}<again/>", s3_doc("CORSConfiguration", &ok));
    assert!(parse_bucket_cors_config(trailing.as_bytes()).is_err(), "content after the document element");
}

/// Regression: the element reader recursed once per nesting level, so a 15 KB body of nested elements overflowed the
/// stack and aborted the whole server. Nesting is now bounded.
#[test]
fn nesting_beyond_the_limit_is_an_error_not_a_stack_overflow() {
    let nested = |depth: usize| {
        format!("<CORSConfiguration>{}{}</CORSConfiguration>", "<a>".repeat(depth), "</a>".repeat(depth))
    };
    let error = parse_bucket_cors_config(nested(100_000).as_bytes()).expect_err("hostile depth");
    assert!(error.to_string().contains("nested deeper"), "{error}");
    let shallow = parse_bucket_cors_config(nested(3).as_bytes()).expect_err("unknown element");
    assert!(shallow.to_string().contains("unexpected element <a>"), "{shallow}");
}
