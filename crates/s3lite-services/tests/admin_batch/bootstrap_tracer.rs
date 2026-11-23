//! The events of the start of the node: they are kept up to a limit and published to a trace subscriber on request.
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{TraceInfo, TraceType, TRACE_BOOTSTRAP};
use s3lite_service_core::cmd::{BOOTSTRAP_TRACE_LIMIT, BootstrapTracer};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::pubsub;

fn event(message: &str) -> TraceInfo {
    TraceInfo { trace_type: TRACE_BOOTSTRAP, message: message.to_string(), ..Default::default() }
}

#[test]
fn the_tracer_keeps_what_it_is_given_in_order_up_to_its_limit() {
    let tracer = BootstrapTracer::default();
    assert!(tracer.events().is_empty());
    tracer.record(event("first"));
    tracer.record(event("second"));
    let messages: Vec<String> = tracer.events().into_iter().map(|recorded| recorded.message).collect();
    assert_eq!(messages, ["first", "second"]);

    for index in 0..BOOTSTRAP_TRACE_LIMIT + 10 {
        tracer.record(event(&format!("later {index}")));
    }
    assert_eq!(tracer.events().len(), BOOTSTRAP_TRACE_LIMIT + 1, "events beyond the limit are dropped");
}

#[tokio::test]
async fn publishing_sends_the_events_with_a_message_to_a_subscriber_of_the_bootstrap_trace() {
    let tracer = BootstrapTracer::default();
    tracer.record(event("kept"));
    tracer.record(event(""));
    tracer.record(event("also kept"));

    let bus = pubsub::new::<TraceInfo, TraceType>(0);
    let (sender, mut receiver) = tokio::sync::mpsc::channel(10);
    let stop = tokio_util::sync::CancellationToken::new();
    bus.subscribe(TRACE_BOOTSTRAP, sender, stop.clone(), None).unwrap();

    tracer.publish(&Ctx::background(), &bus);
    assert_eq!(receiver.recv().await.unwrap().message, "kept");
    assert_eq!(receiver.recv().await.unwrap().message, "also kept");
    assert!(receiver.try_recv().is_err(), "an event without a message is not published");

    let cancelled = Ctx::background().child();
    cancelled.cancel();
    tracer.publish(&cancelled, &bus);
    assert!(receiver.try_recv().is_err(), "nothing is published for a cancelled context");
    stop.cancel();
}
