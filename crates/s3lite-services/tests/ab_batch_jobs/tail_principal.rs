//! A submitter whose token cannot be checked because the key that signs it is not to be had: an outage, not a refusal.
use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_that_cannot_be_checked_for_want_of_the_signing_key_is_an_outage_and_not_a_refusal() {
    let server = TestServer::start("tail-signing-key").await;
    job_user(&server, "worker").await;
    let temporary = temporary_credentials(&server, "worker", "", None).await;
    let submitter = submitter_of(&server, &temporary);
    // with site replication the tokens are signed by the key of the replicator, which this cluster has not got
    let site = s3lite_site_repl::site_replication_system(&server.app.repl);
    *site.enabled.write() = true;
    let outcome = Some(submitter).principal(auth_of(&server), &Ctx::background()).await;
    *site.enabled.write() = false;
    let error = outcome.failure();
    assert!(is_batch_job_unavailable(&error), "{error:#}");
}
