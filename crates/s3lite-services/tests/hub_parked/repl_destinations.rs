//! The check of the destinations of a replication configuration: the ARN of a target must be one of a replication target the
//! server knows, its bucket must be there (with Object Lock when the source has it), and it must not be this server.
use s3lite_config::internal::config;
use s3lite_types::reloc::api_errors::{
    APIError, APIErrorCode, ERROR_CODES, ERR_BUCKET_REMOTE_ARN_INVALID,
    ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_kernel::domain::kernel::arn;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::ErrorCodeMapExt;
use s3lite_service_core::cmd::replication_types::{
    ValidateReplicationDestinationOptions, get_replication_config,
    validate_replication_destination,
};
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use super::repl_bed::{Replication, SOURCE};
use s3lite_services::internal::bucket::replication;
use s3lite_ctx::Ctx;

fn code_of(error: APIErrorCode) -> String {
    ERROR_CODES.to_api_err_with_err(error, None).code
}

async fn validate(bed: &Replication, config: &replication::Config, options: Option<&ValidateReplicationDestinationOptions>) -> (bool, APIError) {
    validate_replication_destination(bed.server.app, &Ctx::background(), SOURCE, config, options).await
}

async fn configured(bed: &Replication) -> replication::Config {
    get_replication_config(&bed.server.app.buckets, &Ctx::background(), SOURCE).await.expect("the configuration").expect("a configuration")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_destination_that_names_no_known_replication_target_is_refused_with_the_reason() {
    let bed = Replication::start("repl-dest-refused").await;
    let config = configured(&bed).await;
    assert!(validate(&bed, &config, None).await.1.code.is_empty(), "the configured destination is fine");

    let (_, no_rule) = validate(&bed, &replication::Config::default(), None).await;
    assert!(!no_rule.code.is_empty(), "a configuration without a destination has no target");
    let named = |arn: &str| replication::Config { role_arn: arn.to_string(), ..Default::default() };
    assert_eq!(validate(&bed, &named("not an arn"), None).await.1.code, code_of(ERR_BUCKET_REMOTE_ARN_INVALID));
    let wrong_type = validate(&bed, &named("arn:minio:ilm::id:dst"), None).await.1;
    assert!(!wrong_type.code.is_empty() && wrong_type.code != code_of(ERR_BUCKET_REMOTE_ARN_INVALID), "a target of another service");
    let unknown = validate(&bed, &named("arn:minio:replication::unknown-id:dst"), None).await.1;
    assert!(!unknown.code.is_empty() && unknown.code != wrong_type.code, "a replication target that is not set up");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bucket_of_a_destination_is_checked_when_asked_and_a_readiness_answer_is_asked_for_once() {
    let bed = Replication::start("repl-dest-bucket").await;
    let config = configured(&bed).await;
    let with_bucket = ValidateReplicationDestinationOptions { check_remote_bucket: true, ..Default::default() };
    assert!(validate(&bed, &config, Some(&with_bucket)).await.1.code.is_empty());

    let ready = ValidateReplicationDestinationOptions { check_ready: true, ..Default::default() };
    assert!(validate(&bed, &config, Some(&ready)).await.1.code.is_empty());
    assert_eq!(ready.check_ready_err.len(), 1, "the answer of the endpoint is kept");
    let asked = bed.requests().len();
    assert!(validate(&bed, &config, Some(&ready)).await.1.code.is_empty());
    assert_eq!(bed.requests().len(), asked, "the endpoint is not asked again");

    bed.remote.state.lock().bucket_exists = false;
    let (_, missing) = validate(&bed, &config, Some(&with_bucket)).await;
    assert_eq!(missing.code, code_of(ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_destination_at_the_port_of_this_server_is_reported_as_the_server_itself() {
    let bed = Replication::start("repl-dest-self").await;
    let config = configured(&bed).await;
    let (same, error) = validate(&bed, &config, None).await;
    assert!(!same && error.code.is_empty());

    let port = bed.remote.endpoint().rsplit(':').next().expect("a port").to_string();
    *bed.server.app.cells.rt.srv_port.write() = port;
    let (same, error) = validate(&bed, &config, None).await;
    assert!(same, "the endpoint is a local one on the port of the server");
    assert!(error.code.is_empty());
}
