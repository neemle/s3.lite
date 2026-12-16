//! The console log through the face of a log target: what it is, what it takes and what it counts.

use s3lite_ctx::Ctx;
use s3lite_logsink::internal::logger::Target;
use s3lite_metrics_types::console_logger::new_console_logger;

#[tokio::test]
async fn entries_are_delivered_and_other_things_refused() {
    let ctx = Ctx::background();
    let sys = new_console_logger(&ctx, Box::new(std::io::sink()));
    let target: &dyn Target = &*sys;
    target.initialize(&ctx).await.expect("nothing to prepare");
    assert!(target.is_online(&ctx) && !target.string().is_empty());
    assert_eq!(target.endpoint(), sys.endpoint());
    assert!(target.type_() == sys.type_());
    let entry = s3lite_admin_types::logger::log::Entry::default();
    target.deliver_entry(&ctx, &entry).expect("delivered");
    target
        .deliver_entry(&ctx, &"a line".to_string())
        .expect_err("the console takes entries only");
    let counted = target.stats();
    assert_eq!((counted.total_messages, counted.failed_messages), (2, 1));
}
