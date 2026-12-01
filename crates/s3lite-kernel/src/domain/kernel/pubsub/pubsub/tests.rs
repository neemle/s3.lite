use super::{new, Mask, Maskable, SubscribeJSONOpts};
use serde::Serialize;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

#[derive(Clone, Serialize)]
struct TraceEvent {
    #[serde(skip)]
    kind: Mask,
    operation: &'static str,
}

impl Maskable for TraceEvent {
    fn mask(&self) -> u64 {
        self.kind.mask()
    }
}

#[tokio::test(start_paused = true)]
async fn a_disconnected_trace_consumer_releases_its_subscription_after_delivery_fails() {
    let traces = new::<TraceEvent, Mask>(1);
    let s3 = Mask(1);
    let tracker = TaskTracker::new();
    let request = CancellationToken::new();
    let (output, mut stream) = mpsc::channel(1);
    traces.subscribe_json(s3, output, request.clone(), SubscribeJSONOpts {
        filter: None,
        tracker: Some(tracker.clone()),
        byte_buffer: None,
    }).unwrap();
    tracker.close();

    traces.publish(TraceEvent { kind: s3, operation: "GetObject" });
    assert_eq!(stream.recv().await.unwrap(), b"{\"operation\":\"GetObject\"}\n");
    drop(stream);
    traces.publish(TraceEvent { kind: s3, operation: "PutObject" });

    tokio::time::timeout(Duration::from_secs(1), tracker.wait()).await
        .expect("the trace reader disconnected and its subscription should have ended");
    assert!(!request.is_cancelled());
    assert_eq!(traces.num_subscribers(s3), 0);
    let (replacement, _stream) = mpsc::channel(1);
    traces.subscribe(s3, replacement, CancellationToken::new(), None).unwrap();
}
