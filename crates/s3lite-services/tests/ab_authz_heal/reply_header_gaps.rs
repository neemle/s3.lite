//! The reply headers of objects whose metadata is odd: sizes that cannot be told, tags that were not asked for, and the
//! metadata the server never sends back.
use anyhow::Result;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_service_core::cmd::{HeaderEnv, set_object_headers};
use s3lite_types::cmd::{ObjectInfo, env};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_services::internal::http as xhttp;

async fn headers_of(object: ObjectInfo, options: ObjectOptions) -> (Result<()>, ::http::HeaderMap) {
    let server = s3lite_testkit::services_server::TestServer::start("header-gaps").await;
    let ctx = Ctx::background();
    let env = HeaderEnv { app: server.app, ctx: &ctx };
    let mut headers = ::http::HeaderMap::new();
    let outcome = set_object_headers(&env, &mut headers, object, None, options).await;
    (outcome, headers)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_whose_original_size_cannot_be_told_is_an_error() {
    let mut object = ObjectInfo { bucket: "bucket".into(), name: "key".into(), size: 5, ..Default::default() };
    object.user_defined.insert(format!("{}compression", RESERVED_METADATA_PREFIX), "klauspost/compress/s2".into());
    let (outcome, _) = headers_of(object, ObjectOptions::default()).await;
    assert!(outcome.is_err(), "a compressed object without a recorded size and parts has no original size");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tags_are_not_reported_for_an_object_without_tags_and_empty_metadata_is_sent_as_it_is() {
    let mut object = ObjectInfo { bucket: "bucket".into(), name: "key".into(), size: 1, ..Default::default() };
    object.user_defined.insert("x-amz-meta-empty".into(), String::new());
    object.user_defined.insert(xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH.into(), "12".into());
    object.user_defined.insert(xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5.into(), "abc".into());
    let options = ObjectOptions { tagging_count: true, tagging: true, ..Default::default() };
    let (outcome, headers) = headers_of(object, options).await;
    outcome.unwrap();
    assert!(headers.get("x-amz-tagging-count").is_none(), "no tags, no count");
    assert_eq!(headers.get("x-amz-meta-empty").map(|value| value.as_bytes().to_vec()), Some(Vec::new()));
    assert!(headers.keys().all(|name| !name.as_str().contains("unencrypted")), "the sizes and hashes of the plain text stay on the server");
}
