//! The object options the S3 handlers build from a request: versions, parts, encryption, replication markers.
use crate::fixture::BUCKET;
use crate::request::{VERSION, head, head_with, object, ssec_headers, trusted};
use s3lite_ctx::Ctx;
use s3lite_errkit::{find, has};
use s3lite_services::cmd::{RequestError, get_opts, put_opts_from_req};
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::{InvalidArgument, InvalidVersionID};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

struct Setup {
    server: TestServer,
}

async fn setup(tag: &str) -> Setup {
    let server = TestServer::start(tag).await;
    server.make_bucket(BUCKET).await;
    Setup { server }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_get_names_its_version_part_and_tag_directive() {
    let node = setup("opts-get").await;
    let request = head(&format!("/{BUCKET}/o?versionId={VERSION}&partNumber=3"), &[("X-Amz-Tagging-Directive", "ACCESS")]);
    let options = get_opts(&node.server.app.buckets, &Ctx::background(), &request, BUCKET, "o").await.unwrap();
    assert_eq!((options.version_id.as_str(), options.part_number, options.tagging), (VERSION, 3, true));
    assert!(!options.versioned && !options.replication_request);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_get_refuses_a_part_number_that_is_not_a_positive_number_or_too_large() {
    let node = setup("opts-part").await;
    for query in ["partNumber=x", "partNumber=0", "partNumber=-1", "partNumber=10001"] {
        let request = head(&format!("/{BUCKET}/o?{query}"), &[]);
        let result = get_opts(&node.server.app.buckets, &Ctx::background(), &request, BUCKET, "o").await;
        assert!(result.is_err(), "{query}");
    }
    let request = head(&format!("/{BUCKET}/o?partNumber=0"), &[]);
    let error = get_opts(&node.server.app.buckets, &Ctx::background(), &request, BUCKET, "o").await.err().expect("an error");
    assert!(has(&error, &RequestError::InvalidArgument));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_id_must_be_the_null_version_or_a_uuid() {
    let node = setup("opts-version").await;
    let ok = head(&format!("/{BUCKET}/o?versionId={NULL_VERSION_ID}"), &[]);
    assert_eq!(get_opts(&node.server.app.buckets, &Ctx::background(), &ok, BUCKET, "o").await.unwrap().version_id, NULL_VERSION_ID);
    let bad = head(&format!("/{BUCKET}/o?versionId=nope"), &[]);
    let error = get_opts(&node.server.app.buckets, &Ctx::background(), &bad, BUCKET, "o").await.err().expect("an error");
    assert_eq!(find::<_, InvalidVersionID>(&error).map(|invalid| invalid.version_id.clone()), Some("nope".to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_get_on_a_versioned_bucket_sees_the_bucket_versioned() {
    let node = setup("opts-versioned").await;
    let options = s3lite_ports::cmd::MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    node.server.objects().make_bucket(&Ctx::background(), "versioned", options).await.unwrap();
    let request = head("/versioned/o", &[]);
    let got = get_opts(&node.server.app.buckets, &Ctx::background(), &request, "versioned", "o").await.unwrap();
    assert!(got.versioned && !got.version_suspended);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_trusted_replication_get_reads_the_delete_marker_header() {
    let node = setup("opts-get-trusted").await;
    let request = head(&format!("/{BUCKET}/o"), &[("x-s3lite-source-deletemarker", "true"), ("X-S3lite-Check-Replication-Ready", "true")]);
    let plain = get_opts(&node.server.app.buckets, &Ctx::background(), &request, BUCKET, "o").await.unwrap();
    assert!(!plain.delete_marker && plain.check_dm_replication_ready);
    let replicated = get_opts(&node.server.app.buckets, &trusted(&request), &request, BUCKET, "o").await.unwrap();
    assert!(replicated.delete_marker && replicated.replication_request);
    let garbled = head(&format!("/{BUCKET}/o"), &[("x-s3lite-source-deletemarker", "maybe")]);
    let error = get_opts(&node.server.app.buckets, &trusted(&garbled), &garbled, BUCKET, "o").await.err().expect("an error");
    assert!(find::<_, InvalidArgument>(&error).is_some_and(|invalid| invalid.object == "o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_proxy_marker_and_the_speed_test_header_reach_the_options() {
    let node = setup("opts-proxy").await;
    let request = head(&format!("/{BUCKET}/o"), &[("X-S3lite-Source-Proxy-Request", "true"), ("X-Amz-Meta-S3lite-Object-Perf", "1")]);
    let options = get_opts(&node.server.app.buckets, &Ctx::background(), &request, BUCKET, "o").await.unwrap();
    assert!(options.proxy_header_set && options.proxy_request && options.speedtest);
    let other = head(&format!("/{BUCKET}/o"), &[("X-S3lite-Source-Proxy-Request", "no")]);
    let options = get_opts(&node.server.app.buckets, &Ctx::background(), &other, BUCKET, "o").await.unwrap();
    assert!(options.proxy_header_set && !options.proxy_request && !options.speedtest);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_get_carries_the_customer_key_and_refuses_a_broken_one() {
    let node = setup("opts-ssec").await;
    let request = head_with(&format!("/{BUCKET}/o"), ssec_headers());
    let options = get_opts(&node.server.app.buckets, &Ctx::background(), &request, BUCKET, "o").await.unwrap();
    assert!(options.server_side_encryption.is_some());
    let broken = head(&format!("/{BUCKET}/o"), &[("x-amz-server-side-encryption-customer-algorithm", "AES256")]);
    assert!(get_opts(&node.server.app.buckets, &Ctx::background(), &broken, BUCKET, "o").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn sse_s3_is_asked_by_header_or_by_the_stored_metadata() {
    let node = setup("opts-sse-s3").await;
    let buckets = &node.server.app.buckets;
    let request = head(&format!("/{BUCKET}/o"), &[("x-amz-server-side-encryption", "AES256")]);
    let options = put_opts_from_req(buckets, &Ctx::background(), &request, object(BUCKET, "o"), None).await.unwrap();
    assert!(options.server_side_encryption.is_some());
    let sealed = std::collections::HashMap::from([(s3lite_services::internal::crypto::META_SEALED_KEY_S3.to_string(), "key".to_string())]);
    let plain = head(&format!("/{BUCKET}/o"), &[]);
    let from_metadata = put_opts_from_req(buckets, &Ctx::background(), &plain, object(BUCKET, "o"), Some(sealed)).await.unwrap();
    assert!(from_metadata.server_side_encryption.is_some());
}
