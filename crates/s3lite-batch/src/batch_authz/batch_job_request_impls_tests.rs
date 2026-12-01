//! The listings a job must be allowed to walk before it touches a single object.
#![warn(unused_must_use)]
use super::*;
use crate::{BatchJobExpire, BatchJobKeyRotateV1, BatchJobPrefix, BatchJobReplicateCredentials, BatchJobReplicateSource, BatchJobReplicateV1};

fn walked_prefixes(requests: &[BatchAuthzRequest]) -> Vec<String> {
    requests.iter().map(|request| request.values.get(&condition::S3_PREFIX.name()).map(|values| values.join(",")).unwrap_or_default()).collect()
}

#[test]
fn a_replication_of_a_local_bucket_walks_every_prefix_it_was_given() {
    let source = BatchJobReplicateSource { bucket: "photos".to_string(), prefix: BatchJobPrefix(vec!["a/".to_string(), "b/".to_string()]), ..Default::default() };
    let job = BatchJobRequest { replicate: Some(BatchJobReplicateV1 { source, ..Default::default() }), ..Default::default() };
    let requests = job.start_authz_requests();

    assert_eq!(requests.len(), 4, "every prefix is walked twice: as objects and as versions");
    assert_eq!(walked_prefixes(&requests), vec!["a/", "a/", "b/", "b/"]);
    assert_eq!(requests[0].action, policy::LIST_BUCKET_ACTION);
    assert_eq!(requests[1].action, policy::LIST_BUCKET_VERSIONS_ACTION);
    assert!(requests.iter().all(|request| request.bucket == "photos"), "a local replication reads its own bucket");
}

#[test]
fn a_replication_from_a_remote_source_lists_nothing_here() {
    let source = BatchJobReplicateSource { bucket: "elsewhere".to_string(), creds: BatchJobReplicateCredentials { access_key: "remote-key".to_string(), secret_key: "remote-secret".to_string(), ..Default::default() }, ..Default::default() };
    let job = BatchJobRequest { replicate: Some(BatchJobReplicateV1 { source, ..Default::default() }), ..Default::default() };

    assert!(job.start_authz_requests().is_empty(), "the remote source is read with the credentials of the definition, not with the submitter's");
    assert_eq!(job.job_sections(), 1);
}

#[test]
fn a_rotation_walks_the_one_prefix_of_the_bucket_it_rewrites() {
    let job = BatchJobRequest { key_rotate: Some(BatchJobKeyRotateV1 { bucket: "photos".to_string(), prefix: "keys/".to_string(), ..Default::default() }), ..Default::default() };
    let requests = job.start_authz_requests();

    assert_eq!(walked_prefixes(&requests), vec!["keys/", "keys/"]);
    assert!(requests.iter().all(|request| request.bucket == "photos"));
}

#[test]
fn an_expire_job_walks_the_canonical_form_of_its_prefixes() {
    let expire = BatchJobExpire { bucket: "photos".to_string(), prefix: BatchJobPrefix(vec!["b/".to_string(), "a/".to_string(), "a/deep/".to_string()]), ..Default::default() };
    let requests = BatchJobRequest { expire: Some(expire), ..Default::default() }.start_authz_requests();

    assert_eq!(walked_prefixes(&requests), vec!["a/", "a/", "b/", "b/"], "a prefix already covered by another is not asked for again");
}

#[test]
fn a_job_without_a_prefix_walks_the_whole_bucket() {
    let requests = BatchJobRequest { expire: Some(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), ..Default::default() }.start_authz_requests();
    assert_eq!(walked_prefixes(&requests), vec!["", ""], "an empty prefix is the whole bucket");
}

#[test]
fn a_definition_holds_the_number_of_job_types_the_pool_has_to_choose_from() {
    assert_eq!(BatchJobRequest::default().job_sections(), 0);
    assert!(BatchJobRequest::default().start_authz_requests().is_empty(), "a definition without a job type walks nothing");

    let two = BatchJobRequest { expire: Some(BatchJobExpire::default()), key_rotate: Some(BatchJobKeyRotateV1::default()), ..Default::default() };
    assert_eq!(two.job_sections(), 2, "a definition with two job types is refused by the pool, not guessed");
}