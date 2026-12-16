//! The console log through the face of a log target: what it is, what it takes and what it counts.

use s3lite_ctx::Ctx;
use s3lite_logsink::internal::logger::Target;
use s3lite_metrics_types::console_logger::new_console_logger;

#[tokio::test]
async fn a_delivered_message_is_counted() {
    let ctx = Ctx::background();
    let sys = new_console_logger(&ctx, Box::new(std::io::sink()));
    let target: &dyn Target = &*sys;
    target.initialize(&ctx).await.expect("nothing to prepare");
    assert!(target.is_online(&ctx) && !target.string().is_empty());
    assert_eq!(target.endpoint(), sys.endpoint());
    assert!(target.type_() == sys.type_());
    target.deliver_entry(&ctx, &"a line".to_string()).expect("delivered");
    assert_eq!(target.stats().total_messages, 1);
}
