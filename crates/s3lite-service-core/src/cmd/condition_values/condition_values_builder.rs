use crate::internal::http as xhttp;
use s3lite_urlkit as url;
use std::collections::HashMap;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_s3client::pkg::tags;
use crate::cmd::{AuthType, IamState, ReqHead, TagCtx, header_or_query_value};
use s3lite_auth::auth;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::AuthType::AuthTypePresigned;
use chrono::SecondsFormat;
use crate::internal::handlers;
use crate::cmd::condition_values::condition_values::{authentication_kind, declared_payload_sha256, merge_client_supplied, principal_type, signature_version};
use crate::cmd::condition_values::constants::{CONDITION_VALUE_FROM_HEADER, CONDITION_VALUE_FROM_QUERY};

/// The condition values of a request while they are collected: the head, its headers under their canonical names (the
/// headers the values were taken from are removed from them, the rest is offered as client supplied values), the kind of
/// authorization of the request and the values so far.
pub struct ConditionValues<'a> {
    pub head: &'a ReqHead,
    pub header: xhttp::hdr::WireMap,
    pub kind: AuthType,
    pub now: s3lite_time::Timestamp,
    pub args: HashMap<String, Vec<String>>,
}

impl<'a> ConditionValues<'a> {
    pub fn new(head: &'a ReqHead) -> Self {
        let header = xhttp::hdr::wire_map(&head.headers);
        let kind = head.auth_type();
        ConditionValues { head, header, kind, now: utc_now(), args: HashMap::new() }
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.args.insert(key.to_string(), vec![value.into()]);
    }

    pub fn authorized(&self) -> bool {
        !xhttp::hdr::wire_get(&self.header, xhttp::AUTHORIZATION).is_empty()
    }

    pub fn add_time_and_transport(&mut self) {
        self.set("CurrentTime", self.now.to_rfc3339_opts(SecondsFormat::Secs, true));
        self.set("EpochTime", self.now.timestamp().to_string());
        self.set("SecureTransport", self.head.secure.to_string());
        self.set("SourceIp", handlers::get_source_ip_raw(&self.head.source()));
        self.set("UserAgent", xhttp::hdr::wire_get(&self.header, "User-Agent"));
        self.set("Referer", xhttp::hdr::wire_get(&self.header, "Referer"));
    }

    pub fn add_identity(&mut self, iam: &IamState, cred: &auth::Credentials) {
        // For derived credentials, check the parent user's permissions.
        let username = if cred.is_temp() || cred.is_service_account() { cred.parent_user.clone() } else { cred.access_key.clone() };
        let principal = principal_type(&username, !cred.claims.is_empty(), username == iam.active_cred.read().access_key);
        self.set("principaltype", principal);
        self.set("userid", username.clone());
        self.set("username", username);
    }

    pub fn add_signature_kind(&mut self) {
        let authorized = self.authorized();
        self.set("signatureversion", signature_version(self.kind, authorized));
        self.set("authType", authentication_kind(self.kind, authorized));
    }

    // Match the version the object layer will act on: newContext and getOpts both TrimSpace this value, so leaving it
    // untrimmed here would let a padded ?versionId=V%20 present a different s3:versionid than the effective version.
    // Null conditions distinguish an absent key from a present key with an empty value: only a request that names a version
    // exposes s3:versionid.
    pub fn add_version(&mut self) {
        let mut vid = self.head.form().get_value(xhttp::VERSION_ID).trim().to_string();
        if vid.is_empty()
            && let Ok(u) = url::parse_text(&xhttp::hdr::wire_get(&self.header, xhttp::AMZ_COPY_SOURCE)) {
            vid = u.query().get_value(xhttp::VERSION_ID).trim().to_string();
        }
        if !vid.is_empty() {
            self.set("versionid", vid);
        }
    }

    pub fn add_location(&mut self, lc: &str) {
        if !lc.is_empty() {
            self.set("LocationConstraint", lc);
        }
    }

    pub fn add_storage_class(&mut self) {
        if let (class, true) = header_or_query_value(&self.header, self.head.form(), xhttp::AMZ_STORAGE_CLASS) {
            self.set(&xhttp::AMZ_STORAGE_CLASS.to_lowercase(), class);
        }
    }

    // s3:signatureAge is derived from the presigned X-Amz-Date rather than from anything the verifier writes back:
    // PutObject and UploadPart authorize before they verify the signature, so a post-verification value is not yet
    // available on the first evaluation. The date is bound by the signature (doesPresignedSignatureMatch rebuilds and
    // compares it), so a forged date only changes the authorization outcome of a request that then fails verification. A date
    // that does not parse leaves the key absent; the verifier rejects the request as ErrMalformedPresignedDate.
    pub fn add_signature_age(&mut self) {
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
    pub fn add_content_sha256(&mut self) {
        if xhttp::hdr::wire_has(&self.header, xhttp::AMZ_CONTENT_SHA256) {
            self.set(xhttp::AMZ_CONTENT_SHA256, declared_payload_sha256(self.head.form(), &self.header));
            xhttp::hdr::wire_remove(&mut self.header, xhttp::AMZ_CONTENT_SHA256);
        }
    }

    pub fn add_tags(&mut self, tags: TagCtx<'_>) {
        let user_tags = tags.request.map_or_else(|| xhttp::hdr::wire_get(&self.header, xhttp::AMZ_OBJECT_TAGGING), str::to_string);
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

    pub fn add_object_lock(&mut self) {
        for obj_lock in [xhttp::AMZ_OBJECT_LOCK_MODE, xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE] {
            if let Some(values) = xhttp::hdr::wire_values(&self.header, obj_lock) {
                self.args.insert(obj_lock.strip_prefix("X-Amz-").unwrap_or(obj_lock).to_string(), values.clone());
            }
            xhttp::hdr::wire_remove(&mut self.header, obj_lock);
        }
    }

    // The two merges fold raw header and query values into the same map the server just filled in. Anything they add is
    // indistinguishable, to a condition, from a value the server derived - and they merge by appending, so a supplied entry
    // sits alongside the real one rather than replacing it. The source check keeps headers and query parameters in their
    // actual roles; isInternalConditionKey keeps both apart from server-derived values.
    pub fn add_client_supplied(&mut self) {
        merge_client_supplied(&mut self.args, self.header.iter(), CONDITION_VALUE_FROM_HEADER);
        merge_client_supplied(&mut self.args, self.head.form().iter(), CONDITION_VALUE_FROM_QUERY);
    }

    pub fn add_claims(&mut self, cred: &auth::Credentials) {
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
