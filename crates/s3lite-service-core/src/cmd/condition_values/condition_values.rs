use crate::internal::http as xhttp;
use s3lite_urlkit as url;
use std::collections::HashMap;
use crate::cmd::{AuthType, IamState, ReqHead, SIGN_V2_ALGORITHM, SIGN_V4_ALGORITHM, TagCtx};
use s3lite_auth::auth;
use crate::cmd::AuthType::{
    AuthTypePostPolicy, AuthTypePresigned, AuthTypePresignedV2, AuthTypeSigned, AuthTypeSignedV2,
    AuthTypeStreamingSigned, AuthTypeStreamingSignedTrailer, AuthTypeStreamingUnsignedTrailer,
};
use crate::cmd::condition_values::condition_values_builder::ConditionValues;
use crate::cmd::condition_values::constants::{CLIENT_SUPPLIED_CONDITION_KEYS, CONDITION_VALUE_FROM_QUERY, INTERNAL_CONDITION_KEYS, INTERNAL_CONDITION_KEY_PREFIXES};
use crate::cmd::condition_values::condition_value_source::ConditionValueSource;

pub fn get_condition_values(iam: &IamState, head: &ReqHead, lc: &str, cred: &auth::Credentials) -> HashMap<String, Vec<String>> {
    get_condition_values_with_existing_tags(iam, head, lc, cred, "")
}

/// The values the policy conditions of a request read (`aws:`, `s3:` and the claim keys), from the head of the request, the
/// credentials of the caller and the tags it is about to write or that the object already has.
pub fn get_condition_values_with_tags(iam: &IamState, head: &ReqHead, lc: &str, cred: &auth::Credentials, tags: TagCtx<'_>) -> HashMap<String, Vec<String>> {
    let mut values = ConditionValues::new(head);
    values.add_time_and_transport();
    values.add_identity(iam, cred);
    values.add_signature_kind();
    values.add_version();
    values.add_location(lc);
    values.add_storage_class();
    values.add_signature_age();
    values.add_content_sha256();
    values.add_tags(tags);
    values.add_object_lock();
    values.add_client_supplied();
    values.add_claims(cred);
    values.args
}

pub fn get_condition_values_with_existing_tags(iam: &IamState, head: &ReqHead, lc: &str, cred: &auth::Credentials, existing_tags: &str) -> HashMap<String, Vec<String>> {
    get_condition_values_with_tags(iam, head, lc, cred, TagCtx { existing: existing_tags, request: None })
}

pub fn accepts_condition_value_source(key: &str, source: ConditionValueSource) -> bool {
    let name = key.to_lowercase();
    let allowed = match CLIENT_SUPPLIED_CONDITION_KEYS.get(name.as_str()) {
        Some(a) => *a,
        None => return true,
    };
    if allowed & source == 0 {
        return false;
    }
    source != CONDITION_VALUE_FROM_QUERY || key == name
}

pub fn is_internal_condition_key(key: &str) -> bool {
    if INTERNAL_CONDITION_KEYS.contains(key) {
        return true;
    }
    for prefix in INTERNAL_CONDITION_KEY_PREFIXES.iter() {
        if key.starts_with(prefix) {
            return true;
        }
    }
    false
}

pub fn principal_type(username: &str, has_claims: bool, is_account: bool) -> &'static str {
    if username.is_empty() {
        "Anonymous"
    } else if is_account {
        "Account"
    } else if has_claims {
        "AssumedRole"
    } else {
        "User"
    }
}

// The signature algorithm a request is signed with (the values of the signatureversion condition key). The unsigned
// streaming form is also valid for a genuinely anonymous request: only header authentication exposes SigV4 values.
pub fn signature_version(kind: AuthType, authorized: bool) -> &'static str {
    match kind {
        AuthTypeSignedV2 | AuthTypePresignedV2 => SIGN_V2_ALGORITHM,
        AuthTypeSigned | AuthTypePresigned | AuthTypeStreamingSigned | AuthTypeStreamingSignedTrailer | AuthTypePostPolicy => SIGN_V4_ALGORITHM,
        AuthTypeStreamingUnsignedTrailer if authorized => SIGN_V4_ALGORITHM,
        _ => "",
    }
}

// How the request carries its authentication (the values of the authType condition key).
pub fn authentication_kind(kind: AuthType, authorized: bool) -> &'static str {
    match kind {
        AuthTypePresignedV2 | AuthTypePresigned => "REST-QUERY-STRING",
        AuthTypeSignedV2 | AuthTypeSigned | AuthTypeStreamingSigned | AuthTypeStreamingSignedTrailer => "REST-HEADER",
        AuthTypeStreamingUnsignedTrailer if authorized => "REST-HEADER",
        AuthTypePostPolicy => "POST",
        _ => "",
    }
}

// The payload hash the verification of the request is made against: the presigned query value (a presigned request is
// unsigned-payload unless it says otherwise) or the first value of the header (the hash of the empty body without it).
pub fn declared_payload_sha256(form: &url::Values, header: &xhttp::hdr::WireMap) -> String {
    let (default, value) = if form.contains_key(xhttp::AMZ_CREDENTIAL) {
        ("UNSIGNED-PAYLOAD", form.get(xhttp::AMZ_CONTENT_SHA256).or_else(|| xhttp::hdr::wire_values(header, xhttp::AMZ_CONTENT_SHA256)))
    } else {
        ("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", xhttp::hdr::wire_values(header, xhttp::AMZ_CONTENT_SHA256))
    };
    value.and_then(|v| v.first()).map_or_else(|| default.to_string(), String::clone)
}

pub fn merge_client_supplied<'a>(args: &mut HashMap<String, Vec<String>>, entries: impl Iterator<Item = (&'a String, &'a Vec<String>)>, source: ConditionValueSource) {
    for (key, values) in entries {
        if key.eq_ignore_ascii_case(xhttp::AMZ_OBJECT_TAGGING) || key.eq_ignore_ascii_case(xhttp::AMZ_STORAGE_CLASS) {
            continue;
        }
        if !accepts_condition_value_source(key, source) || is_internal_condition_key(key) {
            continue;
        }
        args.entry(key.clone()).or_default().extend(values.iter().cloned());
    }
}

#[cfg(test)]
#[path = "condition_values_tests.rs"]
mod condition_values_tests;
