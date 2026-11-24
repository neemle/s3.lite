//! The callbacks that the logger targets call to report a failure once.
use s3lite_config_svc::{config_log_once_console_fn, config_log_once_fn};
use tokio_util::sync::CancellationToken;

#[test]
fn the_logger_targets_report_through_the_callbacks_of_the_configuration() {
    let failure = anyhow::anyhow!("the target cannot deliver");
    config_log_once_fn()(CancellationToken::new(), &failure, "callback-id");
    config_log_once_console_fn()(CancellationToken::new(), &failure, "callback-console-id");
}
