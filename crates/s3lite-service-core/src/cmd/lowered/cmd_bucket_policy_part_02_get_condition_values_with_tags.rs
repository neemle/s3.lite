//! Items lowered out of `cmd/bucket_policy/part_02_get_condition_values_with_tags` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::IamState;
use crate::cmd::AuthType;
use crate::cmd::AuthType::AuthTypePostPolicy;
use crate::cmd::AuthType::AuthTypePresigned;
use crate::cmd::AuthType::AuthTypePresignedV2;
use crate::cmd::AuthType::AuthTypeSigned;
use crate::cmd::AuthType::AuthTypeSignedV2;
use crate::cmd::AuthType::AuthTypeStreamingSigned;
use crate::cmd::AuthType::AuthTypeStreamingSignedTrailer;
use crate::cmd::AuthType::AuthTypeStreamingUnsignedTrailer;
use crate::cmd::CONDITION_VALUE_FROM_HEADER;
use crate::cmd::CONDITION_VALUE_FROM_QUERY;
use crate::cmd::ConditionValueSource;
use std::collections::HashMap;
use crate::cmd::ReqHead;
use crate::cmd::SIGN_V2_ALGORITHM;
use crate::cmd::SIGN_V4_ALGORITHM;
use crate::cmd::TagCtx;
use crate::cmd::accepts_condition_value_source;
use crate::cmd::header_or_query_value;
use crate::cmd::is_internal_condition_key;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use chrono::SecondsFormat;
use s3lite_urlkit as url;
use s3lite_s3client::pkg::tags;
use s3lite_auth::auth;
use crate::internal::handlers;
use crate::internal::http as xhttp;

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

/// The condition values of a request while they are collected: the head, its headers under their canonical names (the
/// headers the values were taken from are removed from them, the rest is offered as client supplied values), the kind of
/// authorization of the request and the values so far.
pub(crate) struct ConditionValues<'a> {
    pub head: &'a ReqHead,
    pub header: xhttp::hdr::GoMap,
    pub kind: AuthType,
    pub now: s3lite_time::Timestamp,
    pub args: HashMap<String, Vec<String>>,
}

impl<'a> ConditionValues<'a> {
    pub fn new(head: &'a ReqHead) -> Self {
        let header = xhttp::hdr::go_map(&head.headers);
        let kind = head.auth_type();
        ConditionValues { head, header, kind, now: utc_now(), args: HashMap::new() }
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.args.insert(key.to_string(), vec![value.into()]);
    }

    pub(crate) fn authorized(&self) -> bool {
        !xhttp::hdr::go_get(&self.header, xhttp::AUTHORIZATION).is_empty()
    }

    pub(crate) fn add_time_and_transport(&mut self) {
        self.set("CurrentTime", self.now.to_rfc3339_opts(SecondsFormat::Secs, true));
        self.set("EpochTime", self.now.timestamp().to_string());
        self.set("SecureTransport", self.head.secure.to_string());
        self.set("SourceIp", handlers::get_source_ip_raw(&self.head.source()));
        self.set("UserAgent", xhttp::hdr::go_get(&self.header, "User-Agent"));
        self.set("Referer", xhttp::hdr::go_get(&self.header, "Referer"));
    }

    pub(crate) fn add_identity(&mut self, iam: &IamState, cred: &auth::Credentials) {
        // For derived credentials, check the parent user's permissions.
        let username = if cred.is_temp() || cred.is_service_account() { cred.parent_user.clone() } else { cred.access_key.clone() };
        let principal = principal_type(&username, !cred.claims.is_empty(), username == iam.active_cred.read().access_key);
        self.set("principaltype", principal);
        self.set("userid", username.clone());
        self.set("username", username);
    }

    pub(crate) fn add_signature_kind(&mut self) {
        let authorized = self.authorized();
        self.set("signatureversion", signature_version(self.kind, authorized));
        self.set("authType", authentication_kind(self.kind, authorized));
    }

    // Match the version the object layer will act on: newContext and getOpts both TrimSpace this value, so leaving it
    // untrimmed here would let a padded ?versionId=V%20 present a different s3:versionid than the effective version.
    // Null conditions distinguish an absent key from a present key with an empty value: only a request that names a version
    // exposes s3:versionid.
    pub(crate) fn add_version(&mut self) {
        let mut vid = self.head.form().get_value(xhttp::VERSION_ID).trim().to_string();
        if vid.is_empty()
            && let Ok(u) = url::parse_text(&xhttp::hdr::go_get(&self.header, xhttp::AMZ_COPY_SOURCE)) {
            vid = u.query().get_value(xhttp::VERSION_ID).trim().to_string();
        }
        if !vid.is_empty() {
            self.set("versionid", vid);
        }
    }

    pub(crate) fn add_location(&mut self, lc: &str) {
        if !lc.is_empty() {
            self.set("LocationConstraint", lc);
        }
    }

    pub(crate) fn add_storage_class(&mut self) {
        if let (class, true) = header_or_query_value(&self.header, self.head.form(), xhttp::AMZ_STORAGE_CLASS) {
            self.set(&xhttp::AMZ_STORAGE_CLASS.to_lowercase(), class);
        }
    }

    // s3:signatureAge is derived from the presigned X-Amz-Date rather than from anything the verifier writes back:
    // PutObject and UploadPart authorize before they verify the signature, so a post-verification value is not yet
    // available on the first evaluation. The date is bound by the signature (doesPresignedSignatureMatch rebuilds and
    // compares it), so a forged date only changes the authorization outcome of a request that then fails verification. A date
    // that does not parse leaves the key absent; the verifier rejects the request as ErrMalformedPresignedDate.
    pub(crate) fn add_signature_age(&mut self) {
        if self.kind == AuthTypePresigned
            && let Ok(signed_date) = s3lite_time::Timestamp::parse_iso8601_basic(&self.head.form().get_value(xhttp::AMZ_DATE)) {
            self.set("signatureAge", (self.now - signed_date).num_milliseconds().to_string());
        }
    }

    // s3:x-amz-content-sha256 must name the payload hash the request is actually verified and enforced against, and only
    // one such value. Presence of the header controls whether the key exists at all (AWS documents that the query-string form
    // does not populate it), but the value comes from the same selection getContentSha256Cksum makes for verification: the
    // presigned query value takes precedence over the header, and a repeated header contributes only its first value.
    // Exposing every raw header value instead let a request satisfy a policy with a value the verifier never checked.
    pub(crate) fn add_content_sha256(&mut self) {
        if xhttp::hdr::go_has(&self.header, xhttp::AMZ_CONTENT_SHA256) {
            self.set(xhttp::AMZ_CONTENT_SHA256, declared_payload_sha256(self.head.form(), &self.header));
            xhttp::hdr::go_remove(&mut self.header, xhttp::AMZ_CONTENT_SHA256);
        }
    }

    pub(crate) fn add_tags(&mut self, tags: TagCtx<'_>) {
        let user_tags = tags.request.map_or_else(|| xhttp::hdr::go_get(&self.header, xhttp::AMZ_OBJECT_TAGGING), str::to_string);
        if !user_tags.is_empty()
            && let Ok(tag) = tags::parse_object_tags(&user_tags) {
            let tag_map = tag.to_map();
            for (k, v) in tag_map.iter() {
                self.set(&path_join(&["RequestObjectTag", k]), v.clone());
            }
            self.args.insert("RequestObjectTagKeys".to_string(), tag_map.keys().cloned().collect());
        }
        if !tags.existing.is_empty()
            && let Ok(tag) = tags::parse_object_tags(tags.existing) {
            for (k, v) in tag.to_map().iter() {
                self.set(&path_join(&["ExistingObjectTag", k]), v.clone());
            }
        }
    }

    pub(crate) fn add_object_lock(&mut self) {
        for obj_lock in [xhttp::AMZ_OBJECT_LOCK_MODE, xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE] {
            if let Some(values) = xhttp::hdr::go_values(&self.header, obj_lock) {
                self.args.insert(obj_lock.strip_prefix("X-Amz-").unwrap_or(obj_lock).to_string(), values.clone());
            }
            xhttp::hdr::go_remove(&mut self.header, obj_lock);
        }
    }

    // The two merges fold raw header and query values into the same map the server just filled in. Anything they add is
    // indistinguishable, to a condition, from a value the server derived - and they merge by appending, so a supplied entry
    // sits alongside the real one rather than replacing it. The source check keeps headers and query parameters in their
    // actual roles; isInternalConditionKey keeps both apart from server-derived values.
    pub(crate) fn add_client_supplied(&mut self) {
        merge_client_supplied(&mut self.args, self.header.iter(), CONDITION_VALUE_FROM_HEADER);
        merge_client_supplied(&mut self.args, self.head.form().iter(), CONDITION_VALUE_FROM_QUERY);
    }

    pub(crate) fn add_claims(&mut self, cred: &auth::Credentials) {
        // JWT specific values: all string claims (without an LDAP specific prefix)
        for (k, v) in cred.claims.iter() {
            if let Some(v_str) = v.as_str() {
                self.set(&k.strip_prefix("ldap").unwrap_or(k).to_lowercase(), v_str);
            }
        }
        // The groups claim could be a list, which makes the claim `jwt:groups` work; without it the groups of the
        // credentials are used.
        let listed = cred.claims.get("groups").and_then(|groups| groups.as_array()).map(|list| {
            list.iter().filter_map(|g| g.as_str().map(str::to_string)).collect::<Vec<String>>()
        });
        match listed {
            Some(groups) if !groups.is_empty() => {
                self.args.insert("groups".to_string(), groups);
            }
            _ if !self.args.contains_key("groups") && !cred.groups.is_empty() => {
                self.args.insert("groups".to_string(), cred.groups.clone());
            }
            _ => {}
        }
    }
}

// The payload hash the verification of the request is made against: the presigned query value (a presigned request is
// unsigned-payload unless it says otherwise) or the first value of the header (the hash of the empty body without it).
pub(crate) fn declared_payload_sha256(form: &url::Values, header: &xhttp::hdr::GoMap) -> String {
    let (default, value) = if form.contains_key(xhttp::AMZ_CREDENTIAL) {
        ("UNSIGNED-PAYLOAD", form.get(xhttp::AMZ_CONTENT_SHA256).or_else(|| xhttp::hdr::go_values(header, xhttp::AMZ_CONTENT_SHA256)))
    } else {
        ("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", xhttp::hdr::go_values(header, xhttp::AMZ_CONTENT_SHA256))
    };
    value.and_then(|v| v.first()).map_or_else(|| default.to_string(), String::clone)
}

pub(crate) fn principal_type(username: &str, has_claims: bool, is_account: bool) -> &'static str {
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
pub(crate) fn signature_version(kind: AuthType, authorized: bool) -> &'static str {
    match kind {
        AuthTypeSignedV2 | AuthTypePresignedV2 => SIGN_V2_ALGORITHM,
        AuthTypeSigned | AuthTypePresigned | AuthTypeStreamingSigned | AuthTypeStreamingSignedTrailer | AuthTypePostPolicy => SIGN_V4_ALGORITHM,
        AuthTypeStreamingUnsignedTrailer if authorized => SIGN_V4_ALGORITHM,
        _ => "",
    }
}

// How the request carries its authentication (the values of the authType condition key).
pub(crate) fn authentication_kind(kind: AuthType, authorized: bool) -> &'static str {
    match kind {
        AuthTypePresignedV2 | AuthTypePresigned => "REST-QUERY-STRING",
        AuthTypeSignedV2 | AuthTypeSigned | AuthTypeStreamingSigned | AuthTypeStreamingSignedTrailer => "REST-HEADER",
        AuthTypeStreamingUnsignedTrailer if authorized => "REST-HEADER",
        AuthTypePostPolicy => "POST",
        _ => "",
    }
}

pub(crate) fn merge_client_supplied<'a>(args: &mut HashMap<String, Vec<String>>, entries: impl Iterator<Item = (&'a String, &'a Vec<String>)>, source: ConditionValueSource) {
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
