//! The requests of the surface sent by callers whose policies allow a part of them: a reader that cannot list, a lister, a writer,
//! a caller allowed by the tags of the object, a caller that is refused some actions. Each request is run once for every
//! storage call that fails in turn, so that every step that asks for a permission meets both its answers.
use crate::tests::access::user_with_document;
use crate::tests::faults::bucket_failing::site;
use crate::tests::faults::site::Site;
use crate::tests::faults::by_method::{Case, bucket_cases, copy_cases, list_cases, multipart_cases, object_cases};
use crate::tests::faults::by_variant::{copy_variants, creation_variants, delete_variants, digest_variants, list_variants, version_variants, read_variants, replica_variants, select_variants, variant_cases};
use crate::tests::run;

const READER: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion","s3:GetObjectTagging","s3:GetBucketLocation"],"Resource":["arn:aws:s3:::*"]}]}"#;
const LISTER: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket","s3:ListBucketVersions","s3:ListBucketMultipartUploads","s3:ListMultipartUploadParts","s3:GetBucketLocation"],"Resource":["arn:aws:s3:::*"]}]}"#;
const WRITER: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject","s3:DeleteObject","s3:AbortMultipartUpload","s3:PutObjectTagging","s3:DeleteObjectTagging","s3:CreateBucket"],"Resource":["arn:aws:s3:::*"]}]}"#;
const TAGGED: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectAttributes","s3:GetObjectVersion"],"Resource":["arn:aws:s3:::*"],"Condition":{"StringEquals":{"s3:ExistingObjectTag/a":"b"}}},{"Effect":"Allow","Action":["s3:PutObject","s3:DeleteObject","s3:ListBucket"],"Resource":["arn:aws:s3:::*"]}]}"#;
const DENIED: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:*"],"Resource":["arn:aws:s3:::*"]},{"Effect":"Deny","Action":["s3:GetObjectAttributes","s3:GetObjectRetention","s3:PutObjectRetention","s3:GetObjectLegalHold","s3:PutObjectLegalHold","s3:BypassGovernanceRetention","s3:PutBucketObjectLockConfiguration","s3:GetObjectTagging","s3:PutBucketVersioning","s3:ListBucketVersions","s3:GetEncryptionConfiguration","s3:PutObjectTagging"],"Resource":["arn:aws:s3:::*"]}]}"#;
const BUCKET_ADMIN: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutBucketPolicy","s3:GetBucketPolicy","s3:PutLifecycleConfiguration","s3:GetLifecycleConfiguration","s3:PutEncryptionConfiguration","s3:PutBucketNotification","s3:PutReplicationConfiguration","s3:PutBucketTagging","s3:GetBucketTagging","s3:DeleteBucket","s3:ForceDeleteBucket"],"Resource":["arn:aws:s3:::*"]}]}"#;

fn everything() -> Vec<Case> {
    let mut cases = object_cases();
    cases.extend(copy_cases());
    cases.extend(multipart_cases());
    cases.extend(list_cases());
    cases.extend(bucket_cases());
    cases.extend(read_variants());
    cases.extend(copy_variants());
    cases.extend(variant_cases());
    cases.extend(select_variants());
    cases.extend(replica_variants());
    cases.extend(delete_variants());
    cases.extend(list_variants());
    cases.extend(digest_variants());
    cases.extend(version_variants());
    cases.extend(creation_variants());
    cases
}

/// The cases as a caller sends them.
fn sent_by(cases: Vec<Case>, access_key: &str, secret_key: &str) -> Vec<Case> {
    cases
        .into_iter()
        .map(|case| {
            let (access_key, secret_key, build) = (access_key.to_string(), secret_key.to_string(), case.build);
            Case { what: case.what, seed: case.seed, build: Box::new(move |name| build(name).user(&access_key, &secret_key)) }
        })
        .collect()
}

async fn as_caller(name: &'static str, document: &'static str) {
    let site = site().await;
    let (access_key, secret_key) = user_with_document(site.gateway, name, document).await;
    site.all_calls(sent_by(everything(), &access_key, &secret_key)).await;
}

#[test]
fn a_reader_that_cannot_list_meets_the_refusals_of_every_request() {
    run(as_caller("path-reader", READER));
}

#[test]
fn a_lister_that_cannot_read_meets_the_refusals_of_every_request() {
    run(as_caller("path-lister", LISTER));
}

#[test]
fn a_writer_that_cannot_read_meets_the_refusals_of_every_request() {
    run(as_caller("path-writer", WRITER));
}

#[test]
fn a_caller_allowed_by_the_tags_of_the_objects_meets_the_refusals_of_every_request() {
    run(as_caller("path-tagged", TAGGED));
}

#[test]
fn a_caller_that_is_refused_some_actions_meets_the_refusals_of_every_request() {
    run(as_caller("path-denied", DENIED));
}

#[test]
fn a_caller_that_administers_the_buckets_but_reads_nothing_meets_the_refusals_of_every_request() {
    run(as_caller("path-bucket-admin", BUCKET_ADMIN));
}

const EVERYTHING: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:*"],"Resource":["arn:aws:s3:::*"]}]}"#;

/// The case once for each storage call that fails, the bucket of each run being made before the server became a site of a site
/// replication (with no peer): the configuration of the buckets belongs to the site.
async fn each_call_in_a_site(site: &Site, case: &Case) {
    let gateway = site.gateway;
    let peers = s3lite_services::cmd::site_replication_system(&gateway.state.repl);
    let current = parking_lot::Mutex::new(String::new());
    let replies = site
        .faulty
        .sweep(
            || {
                *peers.enabled.write() = false;
                let name = gateway.bucket_name("site");
                *current.lock() = name.clone();
                (case.seed)(gateway, name)
            },
            || {
                *peers.enabled.write() = true;
                let request = (case.build)(&current.lock());
                request.send(gateway)
            },
        )
        .await;
    *peers.enabled.write() = false;
    for reply in replies {
        assert!(reply.status.is_success() || reply.status.is_redirection() || reply.body.is_empty() || !reply.error_code().is_empty(), "{}: {}", case.what, reply.shown());
    }
}

#[test]
fn the_buckets_of_a_site_of_a_site_replication_meet_its_refusals() {
    run(async {
        let site = site().await;
        let (access_key, secret_key) = user_with_document(site.gateway, "site-everything", EVERYTHING).await;
        for cases in [bucket_cases(), sent_by(bucket_cases(), &access_key, &secret_key), version_variants()] {
            for case in &cases {
                each_call_in_a_site(&site, case).await;
            }
        }
    });
}
