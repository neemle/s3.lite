//! The console log as a log target: it can be cancelled and be told from the other targets.
use s3lite_ctx::Ctx;
use s3lite_logsink::internal::logger::Target;
use s3lite_metrics_types::console_logger::{new_console_logger, HTTPConsoleLoggerSys};

#[tokio::test]
async fn the_console_target_cancels_and_is_told_by_its_type() {
    let sys = new_console_logger(&Ctx::background(), Box::new(std::io::sink()));
    let target: &dyn Target = &*sys;
    target.cancel();
    assert!(target.as_any().is::<HTTPConsoleLoggerSys>());
}
