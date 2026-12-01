//! The preconditions a write is checked against: which condition refuses the PUT with 412, which lets it go on, when the
//! stored object must not be asked to decrypt, and when a replica write is skipped because that version is stored already.
use super::*;
use crate::ctx::{head_of, new_ctx};
use http::HeaderMap;
use s3lite_http::internal::http::ConnMeta;
use s3lite_services::cmd::{AppState, ReplicaTrust};
use s3lite_time::Timestamp;

const ETAG: &str = "5b3c2a8-3";

/// The process state of the checks: only the host configuration and the KMS slot of it are read here.
fn state() -> &'static AppState {
    static STATE: std::sync::OnceLock<&'static AppState> = std::sync::OnceLock::new();
    *STATE.get_or_init(|| Box::leak(Box::new(AppState::new())))
}

fn head(pairs: &[(&str, &str)]) -> ReqHead {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(http::HeaderName::from_bytes(name.as_bytes()).expect("a valid header name"), http::HeaderValue::from_str(value).expect("a valid header value"));
    }
    head_of(&http::Method::PUT, &http::Uri::from_static("/bucket/key"), &headers, &ConnMeta::detached())
}

/// The request context of a write, with the request id the refusal has to carry back.
fn context(asked: &ReqHead, replica: bool) -> Ctx {
    let host = state().host_ports();
    let ctx = new_ctx(host, host, "PutObject", ("bucket", "key"), asked, Some("req-7".to_string()));
    if replica {
        ctx.with_value(ReplicaTrust(true))
    } else {
        ctx
    }
}

fn stored() -> ObjectInfo {
    ObjectInfo { e_tag: ETAG.to_string(), mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"), ..Default::default() }
}

/// An object sealed under a customer key: the metadata entry that says so is enough to know it is encrypted.
fn sealed(mut oi: ObjectInfo) -> ObjectInfo {
    oi.user_defined.insert(crypto::META_SEALED_KEY_SSEC.to_string(), "sealed-key".to_string());
    oi
}

fn ssec_options() -> ObjectOptions {
    ObjectOptions { user_defined: [(crypto::META_SEALED_KEY_SSEC.to_string(), "sealed-key".to_string())].into_iter().collect(), ..Default::default() }
}

fn asked(conditions: &[(&str, &str)], oi: &ObjectInfo, options: &ObjectOptions, replica: bool, mode: Mode) -> Option<S3Error> {
    let head = head(conditions);
    let ctx = context(&head, replica);
    s3lite_rt::block_on(check(state().host_ports(), &ctx, &head, oi.clone(), (options, mode)))
}

#[test]
fn a_stored_object_without_any_condition_is_written_over() {
    assert!(asked(&[], &stored(), &ObjectOptions::default(), false, Mode::Decrypt).is_none());
}

#[test]
fn an_if_match_of_the_stored_etag_lets_the_write_go_on() {
    let exact = asked(&[(xhttp::IF_MATCH, &format!("\"{ETAG}\""))], &stored(), &ObjectOptions::default(), false, Mode::Decrypt);
    assert!(exact.is_none());
    let star = asked(&[(xhttp::IF_MATCH, "*")], &stored(), &ObjectOptions::default(), false, Mode::Decrypt);
    assert!(star.is_none(), "a star matches every stored object");
    let weak = asked(&[(xhttp::IF_MATCH, &format!("W/\"{ETAG}\""))], &stored(), &ObjectOptions::default(), false, Mode::Decrypt);
    assert!(weak.is_some(), "If-Match is a strong comparison: the weak spelling of the stored ETag does not match it");
}

#[test]
fn an_if_match_of_another_etag_refuses_the_write_and_names_the_stored_object() {
    let refused = asked(&[(xhttp::IF_MATCH, "\"00000000\"")], &stored(), &ObjectOptions::default(), false, Mode::Decrypt).expect("the client asked for a version that is not the stored one");
    assert_eq!(refused.code(), from_code(ERR_PRECONDITION_FAILED).code());
    assert_eq!(refused.status_code(), Some(http::StatusCode::PRECONDITION_FAILED));
    let sent = refused.headers().expect("412 carries the headers of the stored object");
    assert_eq!(sent.get(http::header::ETAG).and_then(|value| value.to_str().ok()), Some(format!("\"{ETAG}\"")).as_deref());
    assert_eq!(sent.get(http::header::LAST_MODIFIED).and_then(|value| value.to_str().ok()), Some(stored().mod_time.to_http_date().as_str()));
    assert_eq!(refused.request_id(), Some("req-7"), "the refusal is answered with the id of the request it refuses");
}

#[test]
fn an_if_none_match_of_the_stored_etag_refuses_the_write() {
    let same = asked(&[(xhttp::IF_NONE_MATCH, &format!("\"{ETAG}\""))], &stored(), &ObjectOptions::default(), false, Mode::Decrypt);
    assert!(same.is_some(), "the client does not want the version that is stored, so the write cannot go on");
    let other = asked(&[(xhttp::IF_NONE_MATCH, "\"00000000\"")], &stored(), &ObjectOptions::default(), false, Mode::Decrypt);
    assert!(other.is_none());
    let star = asked(&[(xhttp::IF_NONE_MATCH, "*")], &stored(), &ObjectOptions::default(), false, Mode::Decrypt);
    assert!(star.is_some(), "a star matches every stored object, so If-None-Match refuses the write");
}

#[test]
fn a_condition_does_not_apply_to_an_object_that_is_not_there_or_to_a_delete_marker() {
    let missing = asked(&[(xhttp::IF_MATCH, "\"00000000\"")], &ObjectInfo::default(), &ObjectOptions::default(), false, Mode::Decrypt);
    assert!(missing.is_none(), "an object with no modification time is not there: the upload goes on");
    let marker = ObjectInfo { delete_marker: true, ..stored() };
    let marked = asked(&[(xhttp::IF_MATCH, "\"00000000\"")], &marker, &ObjectOptions::default(), false, Mode::Decrypt);
    assert!(marked.is_none(), "a delete marker on top does not stop the upload either");
}

#[test]
fn a_replica_write_of_the_same_version_and_etag_is_skipped() {
    let options = ObjectOptions { preserve_e_tag: ETAG.to_string(), version_id: "v-9".to_string(), ..Default::default() };
    let oi = ObjectInfo { version_id: "v-9".to_string(), ..stored() };
    let skipped = asked(&[], &oi, &options, true, Mode::Decrypt).expect("the version the replica brings is stored already");
    assert_eq!(skipped.code(), from_code(ERR_PRECONDITION_FAILED).code());
}

#[test]
fn a_replica_write_is_not_skipped_when_the_version_or_the_etag_differs() {
    let oi = ObjectInfo { version_id: "v-9".to_string(), ..stored() };
    let other_version = ObjectOptions { preserve_e_tag: ETAG.to_string(), version_id: "v-1".to_string(), ..Default::default() };
    assert!(asked(&[], &oi, &other_version, true, Mode::Decrypt).is_none(), "another version of the same key is written");
    let other_etag = ObjectOptions { preserve_e_tag: "00000000".to_string(), version_id: "v-9".to_string(), ..Default::default() };
    assert!(asked(&[], &oi, &other_etag, true, Mode::Decrypt).is_none());
    let no_etag = ObjectOptions { version_id: "v-9".to_string(), ..Default::default() };
    assert!(asked(&[], &oi, &no_etag, true, Mode::Decrypt).is_none(), "a write that carries no ETag to preserve is not a replay of a stored version");
}

#[test]
fn an_sse_c_replica_is_never_skipped_by_the_already_stored_check() {
    let oi = ObjectInfo { version_id: "v-9".to_string(), ..stored() };
    let options = ObjectOptions { preserve_e_tag: ETAG.to_string(), version_id: "v-9".to_string(), ..ssec_options() };
    assert!(asked(&[], &oi, &options, true, Mode::PutObject).is_none(), "the customer key of the stored copy is not there to verify its ETag, so the retransmission is written");
}

#[test]
fn a_replica_that_carries_newer_tags_is_written_over_the_stored_version() {
    let source_tags = Timestamp::from_unix(1_800_000_000, 0).expect("an instant in range");
    let key = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
    let base = ObjectInfo { version_id: "v-9".to_string(), ..stored() };
    let older = ObjectInfo { user_defined: [(key.clone(), Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range").to_rfc3339_nano())].into_iter().collect(), ..base.clone() };
    let options = ObjectOptions { preserve_e_tag: ETAG.to_string(), version_id: "v-9".to_string(), replication_source_tagging_timestamp: source_tags, ..Default::default() };
    assert!(asked(&[], &older, &options, true, Mode::Decrypt).is_none(), "the replica has newer tags, so its write wins over the stored version");

    let unreadable = ObjectInfo { user_defined: [(key.clone(), "not a timestamp".to_string())].into_iter().collect(), ..base.clone() };
    assert!(asked(&[], &unreadable, &options, true, Mode::Decrypt).is_none(), "a stored tagging timestamp that cannot be read counts as older than the source, so the replica write goes on and replaces the stored version");

    let no_source = ObjectOptions { preserve_e_tag: ETAG.to_string(), version_id: "v-9".to_string(), ..Default::default() };
    assert!(asked(&[], &older, &no_source, true, Mode::Decrypt).is_some(), "a replica that names no tagging timestamp of its source is not newer: the stored version is kept");
}

#[test]
fn an_encrypted_object_the_request_cannot_decrypt_refuses_the_write() {
    let refused = asked(&[], &sealed(stored()), &ObjectOptions::default(), false, Mode::Decrypt).expect("the stored copy is sealed under a customer key the request does not carry");
    assert_ne!(refused.code(), from_code(ERR_PRECONDITION_FAILED).code(), "this is an encryption error, not a failed condition");
}

#[test]
fn a_raw_sse_c_replica_overwrite_does_not_ask_the_stored_object_to_decrypt() {
    let sse_c = [(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "a2V5"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, "ZGlnZXN0")];
    let oi = ObjectInfo { version_id: "v-9".to_string(), user_defined: [(crypto::META_SEALED_KEY_S3.to_string(), "sealed".to_string())].into_iter().collect(), ..stored() };
    let options = ObjectOptions { preserve_e_tag: ETAG.to_string(), version_id: "v-9".to_string(), ..ssec_options() };
    assert!(asked(&sse_c, &oi, &options, true, Mode::PutObject).is_none(), "a damaged copy left by an older bug is repaired by the retransmission, so its metadata is never decrypted");
    let decrypting = asked(&sse_c, &oi, &options, true, Mode::Decrypt).expect("create and complete of a multipart upload always decrypt the stored object");
    assert_ne!(decrypting.code(), from_code(ERR_PRECONDITION_FAILED).code(), "what refuses the write is the encryption, not a failed condition");
}

#[test]
fn a_public_condition_forces_the_decryption_even_for_an_sse_c_replica() {
    let refused = asked(&[(xhttp::IF_MATCH, "\"00000000\"")], &sealed(stored()), &ssec_options(), true, Mode::PutObject).expect("the condition has to be evaluated against the stored object, which needs its ETag");
    assert_eq!(refused.request_id(), Some("req-7"));
}

#[test]
fn the_refusal_of_an_object_with_no_etag_names_only_its_modification_time() {
    let oi = ObjectInfo { mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"), ..Default::default() };
    let error = precondition_failed(&oi);
    let sent = error.headers().expect("412 always carries the modification time");
    assert!(!sent.contains_key(http::header::ETAG), "an object with no ETag answers no ETag");
    assert!(sent.contains_key(http::header::LAST_MODIFIED));
}

#[test]
fn the_etag_comparison_strips_the_quoting_but_neither_the_spaces_nor_the_weakness() {
    assert!(etag_equal(ETAG, &format!("\"{ETAG}\"")), "the quoting of the header is not part of the ETag");
    assert!(!etag_equal(ETAG, &format!("  \"{ETAG}\"  ")), "the regex is anchored at the end of the value, so the spaces around it stay and the value differs");
    assert!(!etag_equal(ETAG, &format!("W/\"{ETAG}\"")), "the weak spelling is another ETag: the strong comparison must not match it");
    assert!(!etag_equal(ETAG, "5b3c2a8-4"));
    assert!(etag_equal(ETAG, " * "), "a star is every ETag");
}
