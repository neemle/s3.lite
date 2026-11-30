//! The bucket notification configuration operations (Put, Get), step by step like the old handlers. Every queue ARN
//! of a stored configuration must name a configured target; a stale one is dropped from the answer.
use crate::cfg_common::{from_stored_xml, malformed, marshaled, to_xml};
use crate::ctx::Cx;
use s3lite_services::cmd::BUCKET_NOTIFICATION_CONFIG;
use s3lite_services::internal::event::{self, Config};
use s3s::dto::{
    GetBucketNotificationConfigurationInput, GetBucketNotificationConfigurationOutput, NotificationConfiguration,
    PutBucketNotificationConfigurationInput, PutBucketNotificationConfigurationOutput,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_notification_configuration(
    request: S3Request<PutBucketNotificationConfigurationInput>,
) -> S3Result<S3Response<PutBucketNotificationConfigurationOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of(&request);
    context.require_bucket(&bucket).await?;
    let config = parsed(&context, &request.input.notification_configuration)?;
    let data = marshaled(&config);
    context.state
        .buckets
        .bucket_metadata_sys
        .update(&context.ctx, &bucket, BUCKET_NOTIFICATION_CONFIG, data)
        .await
        .map_err(|error| context.fail(&error))?;
    context.state.notify.event_notifier.add_rules_map(&bucket, config.to_rules_map());
    Ok(S3Response::new(PutBucketNotificationConfigurationOutput::default()))
}

/// The queues of the request, each naming a known target with valid filter rules; other failures are a malformed
/// document.
fn parsed(context: &Cx, dto: &NotificationConfiguration) -> S3Result<Config> {
    let xml = to_xml(dto);
    let region = context.host.site.snapshot().region();
    let targets = &context.state.notify.event_notifier.target_list();
    event::parse_config(xml.as_slice(), &region, targets).map_err(|error| {
        if event::is_event_error(&error) {
            context.fail(&error)
        } else {
            malformed("The XML you provided was not well-formed")
        }
    })
}

pub(crate) async fn get_bucket_notification_configuration(
    request: S3Request<GetBucketNotificationConfigurationInput>,
) -> S3Result<S3Response<GetBucketNotificationConfigurationOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of(&request);
    context.require_bucket(&bucket).await?;
    let stored = context
        .state
        .buckets
        .bucket_metadata_sys
        .get_notification_config(&bucket)
        .await
        .map_err(|error| context.fail(&error))?;
    let config = current(&context, stored.map(|config| (*config).clone()).unwrap_or_default())?;
    let xml = marshaled(&config);
    from_stored_xml(&xml, &[]).map(|dto: NotificationConfiguration| S3Response::new(GetBucketNotificationConfigurationOutput {
        event_bridge_configuration: dto.event_bridge_configuration,
        lambda_function_configurations: dto.lambda_function_configurations,
        queue_configurations: dto.queue_configurations,
        topic_configurations: dto.topic_configurations,
    }))
}

/// The stored configuration with the region set; a queue whose target no longer exists is left out (older versions let
/// such entries in, the answer must not fail for them).
fn current(context: &Cx, mut config: Config) -> S3Result<Config> {
    let region = context.host.site.snapshot().region();
    config.set_region(&region);
    // `Queue::ensure_valid` fails in two ways: a region other than the site one, or a target that is gone. Writing the
    // region of the site into every queue rules the first out, so only the stale target is left to handle here.
    if let Err(error) = config.ensure_valid(&region, &context.state.notify.event_notifier.target_list()) {
        if let Some(stale) = s3lite_errkit::find::<_, event::ErrARNNotFound>(&error) {
            config.queue_list.retain(|queue| queue.arn != stale.arn);
        }
    }
    Ok(config)
}

#[cfg(test)]
mod tests;
