use super::EnvOverrides;
use crate::internal::config;
use crate::internal::logger::lookup_config_for_sub_sys;
use crate::pkg::env;
use s3lite_ctx::Ctx;
use std::time::Duration;

#[test]
fn legacy_webhooks_keep_the_default_queue_and_request_timeout() {
    let _guard = env::lock_set_env();
    let _overrides = EnvOverrides::set(&[
        (
            "S3LITE_LOGGER_HTTP_ENDPOINT_legacy_queue",
            "https://logs.example/legacy",
        ),
        (
            "S3LITE_AUDIT_LOGGER_HTTP_ENDPOINT_legacy_queue",
            "https://logs.example/audit",
        ),
    ]);
    let ctx = Ctx::background();
    let config = config::Config::default();
    let logger = lookup_config_for_sub_sys(&ctx, &config, config::LOGGER_WEBHOOK_SUB_SYS).unwrap();
    let audit = lookup_config_for_sub_sys(&ctx, &config, config::AUDIT_WEBHOOK_SUB_SYS).unwrap();

    for webhook in [&logger.http["legacy_queue"], &audit.audit_webhook["legacy_queue"]] {
        assert!(webhook.enabled);
        assert_eq!(webhook.http_timeout, Duration::from_secs(5));
        assert_eq!(webhook.queue_size, 100_000);
    }
}
