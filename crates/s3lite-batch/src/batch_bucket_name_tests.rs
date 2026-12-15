//! The validation of every kind of batch job refuses a bucket of this server whose name breaks the S3 naming rules.
use crate::batch_handlers::constants::BATCH_REPL_JOB_API_VERSION;
use crate::batch_objects_tests::BatchObjects;
use crate::batch_rotate::constants::BATCH_KEY_ROTATE_API_VERSION;
use crate::batch_expire::constants::BATCH_EXPIRE_API_VERSION;
use crate::{
    AppState, BatchJobExpire, BatchJobKeyRotateV1, BatchJobReplicateCredentials, BatchJobReplicateSource,
    BatchJobReplicateTarget, BatchJobReplicateV1, BatchJobRequest,
};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::BucketNameInvalid;

const BAD: &str = "Not_A_Bucket";

fn refused(outcome: anyhow::Result<()>) {
    let error = outcome.expect_err("a bucket name that breaks the naming rules is refused");
    let invalid = error.downcast_ref::<BucketNameInvalid>().expect("the refusal is about the bucket name");
    assert_eq!(invalid.bucket, BAD);
}

#[tokio::test]
async fn an_expiry_job_refuses_an_invalid_bucket_name() {
    let store = BatchObjects::default();
    let job = BatchJobRequest::default();
    let expire = BatchJobExpire {
        api_version: BATCH_EXPIRE_API_VERSION.to_string(),
        bucket: BAD.to_string(),
        ..Default::default()
    };

    refused(expire.ensure_valid(&Ctx::background(), &job, &store).await);
}

#[tokio::test]
async fn a_key_rotation_job_refuses_an_invalid_bucket_name() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let store = BatchObjects::default();
    let job = BatchJobRequest::default();
    let rotate = BatchJobKeyRotateV1 {
        api_version: BATCH_KEY_ROTATE_API_VERSION.to_string(),
        bucket: BAD.to_string(),
        ..Default::default()
    };

    refused(rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &store).await);
}

#[tokio::test]
async fn a_replication_job_refuses_an_invalid_name_of_its_local_bucket() {
    let app = AppState::new();
    let store = BatchObjects::default();
    let creds = BatchJobReplicateCredentials {
        access_key: "AKIATARGETKEY".to_string(),
        secret_key: "secret-of-the-far-end".to_string(),
        ..Default::default()
    };
    let mut replicate = BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { bucket: BAD.to_string(), ..Default::default() },
        target: BatchJobReplicateTarget {
            bucket: "archive".to_string(),
            endpoint: "http://target.example.com".to_string(),
            creds,
            ..Default::default()
        },
        ..Default::default()
    };
    let job = BatchJobRequest::default();

    refused(replicate.ensure_valid(&app.repl, &Ctx::background(), &job, &store).await);
}
