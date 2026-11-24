use super::*;
use crate::cmd::AuthType::AuthTypeUnknown;

#[test]
fn the_authentication_of_a_request_is_named_by_how_it_carries_its_signature() {
    assert_eq!(authentication_kind(AuthTypePresigned, false), "REST-QUERY-STRING");
    assert_eq!(authentication_kind(AuthTypePresignedV2, false), "REST-QUERY-STRING");
    assert_eq!(authentication_kind(AuthTypeSigned, false), "REST-HEADER");
    assert_eq!(authentication_kind(AuthTypeSignedV2, false), "REST-HEADER");
    assert_eq!(authentication_kind(AuthTypeStreamingSigned, false), "REST-HEADER");
    assert_eq!(authentication_kind(AuthTypePostPolicy, false), "POST");
    assert_eq!(authentication_kind(AuthTypeStreamingUnsignedTrailer, true), "REST-HEADER");
    assert_eq!(authentication_kind(AuthTypeStreamingUnsignedTrailer, false), "");
    assert_eq!(authentication_kind(AuthTypeUnknown, true), "");
}

#[test]
fn the_keys_of_the_object_tags_a_request_is_judged_by_are_internal_and_the_others_are_not() {
    for prefix in INTERNAL_CONDITION_KEY_PREFIXES {
        assert!(is_internal_condition_key(&format!("{prefix}color")), "{prefix}");
    }
    assert!(!is_internal_condition_key("x-amz-meta-color"));
}

fn values_of(target: &str, headers: &[(&str, &str)], cred: &auth::Credentials, tags: TagCtx<'_>) -> HashMap<String, Vec<String>> {
    let mut map = ::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    let head = ReqHead::new(&::http::Method::PUT, &target.parse::<::http::Uri>().unwrap(), &map, "10.0.0.1:1234", false);
    let state = crate::cmd::AppState::new();
    get_condition_values_with_tags(&state.iam, &head, "", cred, tags)
}

fn eleven_tags() -> String {
    (0..11).map(|index| format!("k{index}=v")).collect::<Vec<_>>().join("&")
}

#[test]
fn what_a_request_names_wrongly_leaves_its_condition_values_out() {
    let anonymous = auth::Credentials::default();
    let none = || TagCtx { existing: "", request: None };

    // a copy source that is no URL names no version, a named one does
    assert!(!values_of("/b/k", &[("x-amz-copy-source", "http://[::1")], &anonymous, none()).contains_key("versionid"));
    assert_eq!(values_of("/b/k", &[("x-amz-copy-source", "/b/k?versionId=v1")], &anonymous, none())["versionid"], vec!["v1".to_string()]);

    // a presigned date that does not parse leaves out the age of the signature, one that parses gives it
    let presigned = |date: &str| format!("/b/k?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=a%2F20240102%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date={date}&X-Amz-Expires=60&X-Amz-Signature=00");
    assert!(!values_of(&presigned("garbage"), &[], &anonymous, none()).contains_key("signatureAge"));
    assert!(values_of(&presigned("20240102T030405Z"), &[], &anonymous, none()).contains_key("signatureAge"));

    // tags that are no tags, in the request and on the object, give no tag values
    let bad = eleven_tags();
    let values = values_of("/b/k", &[("x-amz-tagging", &bad)], &anonymous, TagCtx { existing: &bad, request: None });
    assert!(!values.keys().any(|key| key.contains("ObjectTag")));
}

#[test]
fn the_groups_of_a_caller_are_the_groups_claim_when_it_lists_some_and_the_groups_of_the_credentials_otherwise() {
    let none = || TagCtx { existing: "", request: None };
    let with = |claims: serde_json::Value, groups: &[&str]| auth::Credentials {
        access_key: "alice".into(),
        claims: claims.as_object().unwrap().clone().into_iter().collect(),
        groups: groups.iter().map(|group| group.to_string()).collect(),
        ..Default::default()
    };
    assert_eq!(values_of("/b/k", &[], &with(serde_json::json!({"groups": ["g1", "g2"]}), &["staff"]), none())["groups"], vec!["g1".to_string(), "g2".to_string()]);
    assert_eq!(values_of("/b/k", &[], &with(serde_json::json!({"groups": []}), &["staff"]), none())["groups"], vec!["staff".to_string()]);
    assert!(!values_of("/b/k", &[], &with(serde_json::json!({}), &[]), none()).contains_key("groups"));
}
