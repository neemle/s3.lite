use crate::replication_state_slots::ReplicationStateSlots;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    AppState, BucketConfigRules, BucketEncryptionQueries, BucketMetadataStore,
    BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries,
    ErrorCodeMapExt, HEALTH_CHECK_PATH_PREFIX, HEALTH_CHECK_READINESS_PATH, NO_ERROR, to_api_error,
};
use s3lite_service_core::cmd::hub_ports::{
    HostPorts, LifecycleSysHandle, NotificationTargets, RemoteTargetCatalog,
    ReplicationStatsReports,
};
use s3lite_service_core::cmd::replication_types::{TargetClient, ValidateReplicationDestinationOptions};
use s3lite_types::cmd::{
    BucketRemoteArnTypeInvalid, BucketRemoteIdenticalToSource, BucketRemoteTargetNotFound,
    HTTPRangeSpecMethods, endpoint,
};
use s3lite_types::reloc::api_errors::{
    APIError, ERROR_CODES, ERR_BUCKET_REMOTE_ARN_INVALID, ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE,
    ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR, ERR_REPLICATION_DESTINATION_MISSING_LOCK,
};
use s3lite_types::reloc::hostnet::is_local_host;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use anyhow::anyhow;
use bytes::Bytes;
use s3lite_service_core::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use s3lite_ctx::Ctx;
use s3lite_urlkit as url;
use crate::admin_types;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::replication;
use crate::internal::http as xhttp;

/// validateReplicationDestination returns error if replication destination bucket missing or not configured
/// It also returns true if replication destination is same as this server.
pub async fn validate_replication_destination_in(app: &'static AppState, ctx: &Ctx, bucket: &str, r_cfg: &replication::Config, options: Option<&ValidateReplicationDestinationOptions>) -> (bool, APIError) {
    let default_options = ValidateReplicationDestinationOptions::default();
    let mut validation = DestinationValidation { app, host: app.host_ports(), ctx, bucket, options: options.unwrap_or(&default_options), same_target: false };
    let arns: Vec<String> = if r_cfg.role_arn.is_empty() { r_cfg.rules.iter().map(|rule| rule.destination.string()).collect() } else { vec![r_cfg.role_arn.clone()] };
    if arns.is_empty() {
        return (false, validation.target_not_found());
    }
    for arn in &arns {
        if let Err(error) = validation.check(arn).await {
            return (validation.same_target, error);
        }
    }
    (validation.same_target, NO_ERROR.clone()) // toAPIError(ctx, nil)
}

/// Checks the destinations of a replication config one ARN after the other and remembers whether one of them is this server.
struct DestinationValidation<'a> {
    app: &'static AppState,
    host: HostPorts<'static>,
    ctx: &'a Ctx,
    bucket: &'a str,
    options: &'a ValidateReplicationDestinationOptions,
    same_target: bool,
}

impl DestinationValidation<'_> {
    fn target_not_found(&self) -> APIError {
        to_api_error(self.ctx, &anyhow::Error::new(BucketRemoteTargetNotFound { bucket: self.bucket.to_string(), ..Default::default() }))
    }

    async fn check(&mut self, arn_text: &str) -> std::result::Result<(), APIError> {
        let arn = admin_types::parse_arn(arn_text).map_err(|error| ERROR_CODES.to_api_err_with_err(ERR_BUCKET_REMOTE_ARN_INVALID, Some(&error)))?;
        if arn.type_ != admin_types::REPLICATION_SERVICE {
            return Err(to_api_error(self.ctx, &anyhow::Error::new(BucketRemoteArnTypeInvalid { bucket: self.bucket.to_string(), ..Default::default() })));
        }
        let Some(client) = self.app.repl.targets().get_remote_target_client(self.bucket, arn_text) else {
            return Err(self.target_not_found());
        };
        if self.options.check_remote_bucket {
            self.check_remote_bucket(&client, &arn.bucket).await?;
        } else if self.options.check_ready {
            // if checked bucket, then check the ready is unnecessary
            self.check_ready(&client).await?;
        }
        // validate replication ARN against target endpoint
        let endpoint = client.endpoint_url();
        let self_target = is_local_host(&endpoint.hostname(), &endpoint.port(), &self.host.node.srv_port()).unwrap_or(false);
        self.same_target = self.same_target || self_target;
        Ok(())
    }

    /// validate remote bucket
    async fn check_remote_bucket(&self, client: &TargetClient, remote_bucket: &str) -> std::result::Result<(), APIError> {
        let found = client.bucket_exists(self.ctx, remote_bucket).await.map_err(|error| ERROR_CODES.to_api_err_with_err(ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR, Some(&error)))?;
        if !found {
            let missing = anyhow::Error::new(BucketRemoteTargetNotFound { bucket: remote_bucket.to_string(), ..Default::default() });
            return Err(ERROR_CODES.to_api_err_with_err(ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR, Some(&missing)));
        }
        let lock_enabled = self.app.buckets.bucket_object_lock_sys.get_value(self.bucket).await.is_ok_and(|config| config.lock_enabled);
        if !lock_enabled {
            return Ok(());
        }
        let (lock, ..) = client.get_object_lock_config(self.ctx, remote_bucket).await.map_err(|error| ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_DESTINATION_MISSING_LOCK, Some(&error)))?;
        if lock == objectlock::ENABLED {
            return Ok(());
        }
        Err(ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_DESTINATION_MISSING_LOCK, None))
    }

    /// Asks the endpoint once (the answer is cached in the options) whether it is this very deployment.
    async fn check_ready(&mut self, client: &TargetClient) -> std::result::Result<(), APIError> {
        let endpoint = client.endpoint_url();
        let key = endpoint.string();
        let cached = self.options.check_ready_err.get(&key).map(|entry| entry.value().clone());
        let failure = match cached {
            Some(failure) => failure,
            None => {
                let failure = check_remote_endpoint(self.app, self.ctx, &endpoint.to_net_url()).await.err().map(Arc::new);
                self.options.check_ready_err.insert(key.clone(), failure.clone());
                failure
            }
        };
        if failure.is_some_and(|error| error.is::<BucketRemoteIdenticalToSource>()) {
            self.same_target = true;
            let message = anyhow!("remote target endpoint {key} is self referential");
            return Err(ERROR_CODES.to_api_err_with_err(ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE, Some(&message)));
        }
        Ok(())
    }
}

/// performs a http request to remote endpoint to check if deployment id of remote endpoint is same as
/// local cluster deployment id. This is to prevent replication to self, especially in case of a loadbalancer
/// in front of s3.lite.
pub async fn check_remote_endpoint(app: &'static AppState, ctx: &Ctx, ep_url: &url::URL) -> Result<()> {
    let replication = &app.repl;
    let req_url = url::URL {
        scheme: ep_url.scheme.clone(),
        host: ep_url.host.clone(),
        path: format!("{HEALTH_CHECK_PATH_PREFIX}{HEALTH_CHECK_READINESS_PATH}"),
        ..Default::default()
    };

    let req = http::Request::get(req_url.string()).body(Bytes::new())?;
    let client = replication.remote_target_transport.clone().unwrap_or_else(|| xhttp::DEFAULT_TRANSPORT.clone());
    let response = xhttp::round_trip_ctx(&*client, &ctx.with_timeout(Duration::from_secs(10)), req).await?;
    let amzid = response.headers().get(xhttp::AMZ_REQUEST_HOST_ID).and_then(|value| value.to_str().ok()).unwrap_or_default();
    if app.host_ports().node.is_node_name_hex(amzid) {
        return Err(anyhow::Error::new(BucketRemoteIdenticalToSource {
            endpoint: ep_url.string(),
            ..Default::default()
        }));
    }
    Ok(())
}
