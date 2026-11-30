//! How a batch job tells an outage from a denial, and what it does with each.
#![warn(unused_must_use)]
use super::*;

#[test]
fn an_outage_says_what_was_unavailable_and_keeps_the_error_under_it() {
    let inner = anyhow!("disk is not reachable");
    let refusal = batch_unavailable("object listing unavailable", Some(inner)).expect("an error is always turned into a refusal");
    assert_eq!(refusal.to_string(), "object listing unavailable: disk is not reachable");

    let typed = s3lite_errkit::find::<_, BatchJobUnavailableError>(&refusal).expect("the refusal keeps its type");
    assert_eq!(typed.reason, "object listing unavailable");
    let inner: &dyn std::error::Error = <BatchJobUnavailableError as std::error::Error>::source(&typed).expect("the outage stays reachable as the source");
    assert_eq!(inner.to_string(), "disk is not reachable");
}

#[test]
fn nothing_to_report_is_not_turned_into_a_refusal() {
    assert!(batch_unavailable("object listing unavailable", None).is_none(), "no error, no refusal");
}

#[test]
fn an_outage_that_is_already_classified_is_not_wrapped_twice() {
    let once = batch_unavailable("object listing unavailable", Some(anyhow!("disk is not reachable"))).unwrap();
    let twice = batch_unavailable("saving paused job", Some(once)).unwrap();
    assert_eq!(twice.to_string(), "object listing unavailable: disk is not reachable", "the first reason is the one that names what broke");
    assert!(is_batch_job_unavailable(&twice));
}

#[test]
fn a_listing_that_cannot_find_the_bucket_is_the_buckets_own_answer() {
    for missing in [anyhow!(StorageError::VolumeNotFound), anyhow!(StorageError::VolumeNotFound).context("the volume of the bucket is gone")] {
        let kept = batch_listing_error(missing).expect("a missing bucket is still an answer");
        assert!(is_err_bucket_not_found(&kept), "it is not reclassified as an outage");
        assert!(!is_batch_job_unavailable(&kept), "and it does not pause the job");
    }

    let broken = batch_listing_error(anyhow!("the listing walk failed")).unwrap();
    assert!(is_batch_job_unavailable(&broken), "any other listing failure pauses the job instead");
    assert_eq!(broken.to_string(), "object listing unavailable: the listing walk failed");
}

#[test]
fn a_denial_and_an_outage_both_stop_the_job_and_nothing_else_does() {
    let denial = anyhow::Error::new(BatchJobAuthzError { reason: "the submitter is gone".to_string() });
    assert!(is_batch_job_stopped(&denial), "an authorization refusal ends the job");
    assert!(is_batch_job_stopped(&batch_unavailable("object listing unavailable", Some(anyhow!("disk is not reachable"))).unwrap()));
    assert!(!is_batch_job_stopped(&anyhow!("a version could not be read")), "a plain failure is retried, not stopped");
}

#[test]
fn pausing_a_job_records_why_without_calling_it_a_failure() {
    let mut info = BatchJobInfo::default();
    info.complete = true;
    info.failed = true;
    info.pause(&anyhow!("object listing unavailable: disk is not reachable"));
    assert!(!info.complete && !info.failed, "a paused job is neither finished nor failed");
    assert_eq!(info.paused_reason, "object listing unavailable: disk is not reachable");
}

#[test]
fn an_explicit_denial_already_recorded_wins_over_a_transient_error() {
    let mut info = BatchJobInfo::default();
    info.failure_reason = "the credential that submitted the batch job is no longer valid".to_string();
    info.pause(&anyhow!("object listing unavailable: disk is not reachable"));
    assert!(info.paused_reason.is_empty(), "the denial stands as the reason the job stopped");
    assert_eq!(info.failure_reason, "the credential that submitted the batch job is no longer valid");
}

#[test]
fn the_wait_before_a_retry_grows_with_the_attempts_and_stops_growing_at_five() {
    for retries in 0u32..=6 {
        let capped = 30 * (1u32 << std::cmp::min(retries, 4)) as u64;
        for _ in 0..8 {
            let wait = batch_job_retry_delay(retries);
            assert!(wait >= Duration::from_secs(capped / 2) && wait < Duration::from_secs(capped + capped / 2), "attempt {retries} waits {wait:?}");
        }
    }

    let beyond = batch_job_retry_delay(9);
    assert!(beyond >= Duration::from_secs(240) && beyond < Duration::from_secs(720), "the delay is capped, not doubled forever: {beyond:?}");
}

#[test]
fn an_outage_that_stops_a_job_is_answered_to_the_submitter_as_unavailable() {
    let refusal = batch_unavailable("object listing unavailable", Some(anyhow!("disk is not reachable"))).unwrap();
    let answer = batch_service_unavailable(&refusal);
    assert_eq!(answer.code, "ServiceUnavailable");
    assert_eq!(answer.description, "object listing unavailable: disk is not reachable");
    assert_eq!(answer.http_status_code, http_status(::http::StatusCode::SERVICE_UNAVAILABLE));
}

#[test]
fn without_a_loaded_identity_store_no_batch_job_may_be_decided() {
    assert!(!batch_iam_ready(&IamState::new()), "an empty IAM slot is not a store that is ready to answer");
}