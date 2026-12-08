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
fn the_signature_condition_distinguishes_legacy_and_unsigned_streaming_requests() {
    assert_eq!(signature_version(AuthTypePresignedV2, true), SIGN_V2_ALGORITHM);
    assert_eq!(signature_version(AuthTypeStreamingUnsignedTrailer, true), SIGN_V4_ALGORITHM);
    assert_eq!(signature_version(AuthTypeStreamingUnsignedTrailer, false), "");
}

#[test]
fn object_policies_see_the_requested_storage_class_hash_tags_and_retention() {
    let checksum = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let values = values_of(
        "/records/audit.log",
        &[
            ("x-amz-storage-class", "STANDARD_IA"),
            ("x-amz-content-sha256", checksum),
            ("x-amz-tagging", "owner=archive"),
            ("x-amz-object-lock-mode", "GOVERNANCE"),
        ],
        &auth::Credentials { access_key: "backup-reader".into(), ..Default::default() },
        TagCtx { existing: "owner=records", request: None },
    );

    assert_eq!(values["x-amz-storage-class"], ["STANDARD_IA"]);
    assert_eq!(values[xhttp::AMZ_CONTENT_SHA256], [checksum]);
    assert_eq!(values["RequestObjectTagKeys"], ["owner"]);
    assert_eq!(values["RequestObjectTag/owner"], ["archive"]);
    assert_eq!(values["ExistingObjectTag/owner"], ["records"]);
    assert_eq!(values["Object-Lock-Mode"], ["GOVERNANCE"]);
}

#[test]
fn derived_credentials_supply_their_parent_identity_to_bucket_conditions() {
    let temporary = auth::Credentials {
        access_key: "temporary-directory-session".into(),
        parent_user: "backup-reader".into(),
        session_token: "example-session-token".into(),
        expiration: s3lite_time::Timestamp::now() + std::time::Duration::from_secs(60),
        claims: HashMap::from([("sub".into(), serde_json::json!("backup-reader"))]),
        ..Default::default()
    };
    let service = auth::Credentials {
        access_key: "archive-backup-service".into(),
        parent_user: "backup-reader".into(),
        claims: HashMap::from([(crate::cmd::iam_policy_claim_name_sa(), serde_json::json!("inherited-policy"))]),
        ..Default::default()
    };
    for credentials in [&temporary, &service] {
        let conditions = values_of("/records/backup.json", &[], credentials, TagCtx::default());
        assert_eq!(conditions["username"], ["backup-reader"]);
        assert_eq!(conditions["userid"], ["backup-reader"]);
        assert_eq!(conditions["principaltype"], ["AssumedRole"]);
    }
}

#[test]
fn the_explicit_object_version_is_used_without_falling_back_to_the_copy_source() {
    let credentials = auth::Credentials::default();
    let values = values_of(
        "/records/archive?versionId=774db276-f460-4055-b0c5-d3751b6cb253",
        &[("x-amz-copy-source", "/records/original?versionId=a9d640a2-c379-470d-acec-6c3560c1c51d")],
        &credentials,
        TagCtx::default(),
    );
    assert_eq!(values["versionid"], ["774db276-f460-4055-b0c5-d3751b6cb253"]);
}

#[test]
fn policy_conditions_use_the_list_prefix_from_the_canonically_named_query_parameter() {
    let credentials = auth::Credentials::default();
    let mut headers = ::http::HeaderMap::new();
    headers.insert("prefix", ::http::HeaderValue::from_static("wrong-from-header/"));
    let head = ReqHead::new(
        &::http::Method::GET,
        &::http::Uri::from_static("/records?list-type=2&prefix=allowed%2F&Prefix=wrong%2F"),
        &headers,
        "192.0.2.19:443",
        true,
    );
    let state = crate::cmd::AppState::new();
    let conditions = get_condition_values(&state.iam, &head, "", &credentials);
    assert_eq!(conditions["prefix"], ["allowed/"]);
    assert!(!conditions.contains_key("Prefix"));
    let upload = values_of("/records/audit.log?x-amz-storage-class=STANDARD", &[], &credentials, TagCtx::default());
    assert_eq!(upload["x-amz-storage-class"], ["STANDARD"]);
}

#[test]
fn a_tag_header_supplies_tag_conditions_without_becoming_a_raw_condition() {
    let values = values_of(
        "/records/backup.json",
        &[(xhttp::AMZ_OBJECT_TAGGING, "project=archive")],
        &auth::Credentials::default(),
        TagCtx::default(),
    );
    assert_eq!(values["RequestObjectTag/project"], ["archive"]);
    assert!(!values.contains_key(xhttp::AMZ_OBJECT_TAGGING));
}

#[test]
fn client_headers_and_queries_cannot_replace_the_policy_identity() {
    let credentials = auth::Credentials { access_key: "backup-reader".into(), ..Default::default() };
    let values = values_of(
        "/records/audit?username=another-user",
        &[("userid", "another-user")],
        &credentials,
        TagCtx::default(),
    );
    assert_eq!(values["username"], ["backup-reader"]);
    assert_eq!(values["userid"], ["backup-reader"]);
    assert!(!values.contains_key("Userid"));
}

#[test]
fn duplicate_noncanonical_storage_class_query_keys_have_a_stable_winner() {
    let credentials = auth::Credentials::default();
    for query in [
        "/records/log?X-AMZ-storage-class=GLACIER&x-AMZ-Storage-Class=STANDARD",
        "/records/log?x-AMZ-Storage-Class=STANDARD&X-AMZ-storage-class=GLACIER",
    ] {
        let values = values_of(query, &[], &credentials, TagCtx::default());
        assert_eq!(values["x-amz-storage-class"], ["GLACIER"]);
    }
}

#[test]
fn a_root_bucket_creation_uses_the_account_principal_and_requested_region() {
    let state = crate::cmd::AppState::new();
    let root = auth::Credentials { access_key: "root-storage".into(), ..Default::default() };
    *state.iam.active_cred.write() = root.clone();
    let head = ReqHead::new(
        &::http::Method::PUT,
        &::http::Uri::from_static("/records"),
        &::http::HeaderMap::new(),
        "192.0.2.19:443",
        true,
    );
    let values = get_condition_values(&state.iam, &head, "eu-west-1", &root);
    assert_eq!(values["principaltype"], ["Account"]);
    assert_eq!(values["LocationConstraint"], ["eu-west-1"]);
    assert_eq!(values["SecureTransport"], ["true"]);
}

#[test]
fn the_keys_of_the_object_tags_a_request_is_judged_by_are_internal_and_the_others_are_not() {
    for prefix in INTERNAL_CONDITION_KEY_PREFIXES {
        assert!(is_internal_condition_key(&format!("{prefix}color")), "{prefix}");
    }
    assert!(!is_internal_condition_key("x-amz-meta-color"));
    let named = INTERNAL_CONDITION_KEYS.iter().next().expect("some key is reserved");
    assert!(is_internal_condition_key(named), "a reserved name");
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
    let values = values_of("/b/k", &[], &anonymous, TagCtx { existing: &bad, request: Some(&bad) });
    assert!(!values.keys().any(|key| key.contains("ObjectTag")), "ten tags are the most an object can have");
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
    // a groups claim that is one string is a claim like the others and the groups of the credentials do not replace it
    assert_eq!(values_of("/b/k", &[], &with(serde_json::json!({"groups": "solo"}), &["staff"]), none())["groups"], vec!["solo".to_string()]);
}

#[test]
fn the_payload_hash_a_request_declares_is_the_query_value_the_header_value_or_the_default_of_its_kind() {
    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let form = |pairs: &[(&str, &str)]| {
        let mut values = url::Values::default();
        for (name, value) in pairs {
            values.entry(name.to_string()).or_default().push(value.to_string());
        }
        values
    };
    let header = |hash: Option<&str>| {
        let mut map = ::http::HeaderMap::new();
        if let Some(hash) = hash {
            map.insert(::http::HeaderName::from_static("x-amz-content-sha256"), hash.parse().unwrap());
        }
        xhttp::hdr::wire_map(&map)
    };
    let presigned = [(xhttp::AMZ_CREDENTIAL, "a/20240102/us-east-1/s3/aws4_request")];
    let presigned_with_hash = [(xhttp::AMZ_CREDENTIAL, "a/20240102/us-east-1/s3/aws4_request"), (xhttp::AMZ_CONTENT_SHA256, "from-query")];
    assert_eq!(declared_payload_sha256(&form(&presigned_with_hash), &header(Some("from-header"))), "from-query");
    assert_eq!(declared_payload_sha256(&form(&presigned), &header(Some("from-header"))), "from-header");
    assert_eq!(declared_payload_sha256(&form(&presigned), &header(None)), "UNSIGNED-PAYLOAD");
    assert_eq!(declared_payload_sha256(&form(&[]), &header(Some("from-header"))), "from-header");
    assert_eq!(declared_payload_sha256(&form(&[]), &header(None)), EMPTY);
}
