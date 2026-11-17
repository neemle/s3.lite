//! The bucket notification configuration operations (Put, Get), step by step like the old handlers. Every queue ARN
//! of a stored configuration must name a configured target; a stale one is dropped from the answer.
use crate::cfg_common::{from_stored_xml, malformed, require_bucket, to_xml};
use crate::ctx::Cx;
use s3lite_services::cmd::bucketNotificationConfig;
use s3lite_services::internal::event::{self, Config};
use s3s::dto::{
    GetBucketNotificationConfigurationInput, GetBucketNotificationConfigurationOutput, NotificationConfiguration,
    PutBucketNotificationConfigurationInput, PutBucketNotificationConfigurationOutput,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_notification_configuration(
    req: S3Request<PutBucketNotificationConfigurationInput>,
) -> S3Result<S3Response<PutBucketNotificationConfigurationOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("PutBucketNotification", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let config = parsed(&cx, &req.input.notification_configuration)?;
    let data = s3lite_xmlio::marshal(&config).map_err(|e| cx.fail(&e))?;
    cx.state
        .buckets
        .bucket_metadata_sys
        .Update(&cx.ctx, &bucket, bucketNotificationConfig, data)
        .await
        .map_err(|e| cx.fail(&e))?;
    cx.state.notify.event_notifier.AddRulesMap(&bucket, config.ToRulesMap());
    Ok(S3Response::new(PutBucketNotificationConfigurationOutput::default()))
}

/// The queues of the request, each naming a known target with valid filter rules; other failures are a malformed
/// document.
fn parsed(cx: &Cx, dto: &NotificationConfiguration) -> S3Result<Config> {
    let xml = to_xml(dto)?;
    let region = cx.state.cfg.site.read().Region();
    let targets = &cx.state.notify.event_notifier.targetList;
    event::ParseConfig(xml.as_slice(), &region, targets).map_err(|err| {
        if event::IsEventError(&err) {
            cx.fail(&err)
        } else {
            malformed("The XML you provided was not well-formed")
        }
    })
}

pub(crate) async fn get_bucket_notification_configuration(
    req: S3Request<GetBucketNotificationConfigurationInput>,
) -> S3Result<S3Response<GetBucketNotificationConfigurationOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("GetBucketNotification", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let stored = cx
        .state
        .buckets
        .bucket_metadata_sys
        .GetNotificationConfig(&bucket)
        .await
        .map_err(|e| cx.fail(&e))?;
    let config = current(&cx, stored.map(|c| (*c).clone()).unwrap_or_default())?;
    let xml = s3lite_xmlio::marshal(&config).map_err(|e| cx.fail(&e))?;
    let dto: NotificationConfiguration = from_stored_xml(&xml, &[])?;
    Ok(S3Response::new(GetBucketNotificationConfigurationOutput {
        event_bridge_configuration: dto.event_bridge_configuration,
        lambda_function_configurations: dto.lambda_function_configurations,
        queue_configurations: dto.queue_configurations,
        topic_configurations: dto.topic_configurations,
    }))
}

/// The stored configuration with the region set; a queue whose target no longer exists is left out (older versions let
/// such entries in, the answer must not fail for them).
fn current(cx: &Cx, mut config: Config) -> S3Result<Config> {
    let region = cx.state.cfg.site.read().Region();
    config.SetRegion(&region);
    if let Err(err) = config.Validate(&region, &cx.state.notify.event_notifier.targetList) {
        let Some(stale) = s3lite_errkit::find::<_, event::ErrARNNotFound>(&err) else {
            return Err(cx.fail(&err));
        };
        config.QueueList.retain(|queue| queue.ARN != stale.ARN);
    }
    Ok(config)
}
