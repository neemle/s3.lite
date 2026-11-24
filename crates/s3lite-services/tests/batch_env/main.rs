//! Settings of the batch jobs that come from the environment of the process, which no other test may see: one test of this
//! binary sets them one after the other.
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};

fn root_submitter(server: &TestServer) -> BatchJobSubmitter {
    let credentials = s3lite_services::internal::auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
    new_batch_job_submitter_with(&AuthCtx::of(server.app), &credentials).expect("submitter")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_count_that_is_no_number_or_no_count_refuses_the_job() {
    let server = TestServer::start("batch-env-workers").await;
    server.make_bucket("bucket").await;
    let expire = BatchJobExpire { api_version: "v1".into(), bucket: "bucket".into(), rules: vec![BatchJobExpireFilter { type_: "object".into(), ..Default::default() }], ..Default::default() };
    let rotate = BatchJobKeyRotateV1 { api_version: "v1".into(), bucket: "bucket".into(), ..Default::default() };
    let ctx = Ctx::background();
    for value in ["many", "0"] {
        s3lite_kernel::pkg::envname::override_var("_S3LITE_BATCH_EXPIRATION_WORKERS", Some(value));
        s3lite_kernel::pkg::envname::override_var("_S3LITE_BATCH_KEYROTATION_WORKERS", Some(value));
        let job = BatchJobRequest { id: format!("job-expire-{value}"), expire: Some(expire.clone()), submitter: Some(std::sync::Arc::new(root_submitter(&server))), ..Default::default() };
        let refused = expire.start(&ctx, server.objects(), &job, server.app).await;
        let job = BatchJobRequest { id: format!("job-rotate-{value}"), key_rotate: Some(rotate.clone()), submitter: Some(std::sync::Arc::new(root_submitter(&server))), ..Default::default() };
        let rotation_refused = rotate.start(&ctx, server.objects(), job, server.app).await;
        s3lite_kernel::pkg::envname::drop_override("_S3LITE_BATCH_EXPIRATION_WORKERS");
        s3lite_kernel::pkg::envname::drop_override("_S3LITE_BATCH_KEYROTATION_WORKERS");
        assert!(refused.is_err(), "{value}");
        assert!(rotation_refused.is_err(), "{value}");
    }
}
