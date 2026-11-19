//! The options of the calls when the replication headers are missing, repeated or half there.
use crate::fixture::BUCKET;
use crate::request::{VERSION, head, object, trusted};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::cmd::{complete_multipart_opts, del_opts, put_opts_from_req};
use s3lite_testkit::services_server::TestServer;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

async fn server(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    server.make_bucket(BUCKET).await;
    let versioned = MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), "versioned", versioned).await.unwrap();
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trusted_write_without_source_headers_has_no_source_times() {
    let node = server("replication-headers-none").await;
    let request = head(&format!("/{BUCKET}/o"), &[]);
    let options = put_opts_from_req(&node.app.buckets, &trusted(&request), &request, object(BUCKET, "o"), None).await.unwrap();
    assert!(options.replication_request);
    assert_eq!(options.m_time.unix_nanos(), s3lite_time::Timestamp::default().unix_nanos());
    assert!(options.preserve_e_tag.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trusted_write_may_name_the_null_version() {
    let node = server("replication-headers-null").await;
    let request = head(&format!("/{BUCKET}/o?versionId={NULL_VERSION_ID}"), &[]);
    let options = put_opts_from_req(&node.app.buckets, &trusted(&request), &request, object(BUCKET, "o"), None).await.unwrap();
    assert_eq!(options.version_id, NULL_VERSION_ID);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_named_for_a_directory_object_is_kept() {
    let node = server("replication-headers-dir").await;
    let request = head(&format!("/versioned/dir/?versionId={VERSION}"), &[]);
    let written = put_opts_from_req(&node.app.buckets, &trusted(&request), &request, object("versioned", "dir/"), None).await.unwrap();
    assert_eq!(written.version_id, VERSION);
    let deleted = del_opts(&node.app.buckets, &Ctx::background(), &request, "versioned", "dir/").await.unwrap();
    assert_eq!(deleted.version_id, VERSION);
}

#[test]
fn completing_an_upload_with_a_customer_algorithm_but_no_key_sets_no_key() {
    let request = head("/b/o", &[("x-amz-server-side-encryption-customer-algorithm", "AES256")]);
    let options = complete_multipart_opts(&Ctx::background(), &request, "b", "o").unwrap();
    assert!(options.encrypt_fn.is_none());
}

#[test]
fn the_key_of_a_completed_upload_is_handed_to_the_encryption_hook() {
    let keyed = crate::request::head_with("/b/o", crate::request::ssec_headers());
    let options = complete_multipart_opts(&Ctx::background(), &keyed, "b", "o").unwrap();
    let hook = options.encrypt_fn.expect("a key");
    assert_eq!(hook("base", b"data").len(), 32);
}
