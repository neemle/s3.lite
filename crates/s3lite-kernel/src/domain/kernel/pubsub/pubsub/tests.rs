use super::{new, Mask, Maskable, SubscribeJSONOpts};
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

#[test]
fn trace_masks_distinguish_any_overlap_from_accepting_every_event_flag() {
    let read = Mask(1);
    let write = Mask(2);
    let peer = Mask(4);
    let mut enabled = read | write;
    enabled.set_if(false, peer);
    assert!(enabled.includes(read | write));
    assert!(enabled.overlaps(read | peer));
    assert!(!enabled.includes(read | peer));
    assert!(!enabled.single_type());
    enabled.set_if(true, peer);
    assert_eq!(Maskable::mask(&enabled), 7);
    enabled.from_uint64(peer.mask());
    assert!(enabled.single_type());
    assert!(!enabled.overlaps(read));
}

#[derive(Clone, Serialize)]
struct TraceEvent {
    #[serde(skip)]
    kind: Mask,
    operation: &'static str,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    labels: BTreeMap<(&'static str, &'static str), &'static str>,
}

impl TraceEvent {
    fn new(kind: Mask, operation: &'static str) -> Self {
        Self { kind, operation, labels: BTreeMap::new() }
    }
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

    traces.publish(TraceEvent::new(s3, "GetObject"));
    assert_eq!(stream.recv().await.unwrap(), b"{\"operation\":\"GetObject\"}\n");
    drop(stream);
    traces.publish(TraceEvent::new(s3, "PutObject"));

    tokio::time::timeout(Duration::from_secs(1), tracker.wait()).await
        .expect("the trace reader disconnected and its subscription should have ended");
    assert!(!request.is_cancelled());
    assert_eq!(traces.num_subscribers(s3), 0);
    let (replacement, _stream) = mpsc::channel(1);
    traces.subscribe(s3, replacement, CancellationToken::new(), None).unwrap();
}

#[tokio::test(start_paused = true)]
async fn cancelling_one_trace_subscription_preserves_filters_and_the_other_subscription() {
    let trace = new::<TraceEvent, Mask>(0);
    let read = Mask(1);
    let write = Mask(2);
    let reading = CancellationToken::new();
    let writing = CancellationToken::new();
    let (deliver_read, mut reads) = mpsc::channel(1);
    let (deliver_write, mut writes) = mpsc::channel(1);
    let only_get: super::SubFilter<TraceEvent> = Some(std::sync::Arc::new(|event| event.operation == "GetObject"));
    trace.subscribe(read, deliver_read, reading.clone(), only_get).unwrap();
    trace.subscribe(write, deliver_write, writing.clone(), None).unwrap();
    assert_eq!(trace.subscribers(), 2);

    trace.publish(TraceEvent::new(read, "HeadObject"));
    trace.publish(TraceEvent::new(read, "GetObject"));
    trace.publish(TraceEvent::new(write, "PutObject"));
    assert_eq!(reads.recv().await.unwrap().operation, "GetObject");
    assert_eq!(writes.recv().await.unwrap().operation, "PutObject");
    assert!(reads.try_recv().is_err());

    reading.cancel();
    assert!(reads.recv().await.is_none());
    assert_eq!(trace.num_subscribers(read), 0);
    assert_eq!(trace.num_subscribers(write), 1);
    trace.publish(TraceEvent::new(write, "DeleteObject"));
    assert_eq!(writes.recv().await.unwrap().operation, "DeleteObject");

    writing.cancel();
    assert!(writes.recv().await.is_none());
    assert_eq!(trace.subscribers(), 0);
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_backpressured_json_trace_releases_the_subscription_slot() {
    let trace = new::<TraceEvent, Mask>(1);
    let tracker = TaskTracker::new();
    let request = CancellationToken::new();
    let (tx, mut rx) = mpsc::channel(1);
    let options = || SubscribeJSONOpts {
        filter: None,
        tracker: Some(tracker.clone()),
        byte_buffer: Some(|| b"recycled".to_vec()),
    };
    trace.subscribe_json(Mask(1), tx, request.clone(), options()).unwrap();
    let (other, _) = mpsc::channel(1);
    let rejected = trace.subscribe_json(Mask(1), other, CancellationToken::new(), options()).unwrap_err();
    assert_eq!(rejected.to_string(), "the limit of `1` subscribers is reached");
    tracker.close();

    trace.publish(TraceEvent::new(Mask(1), "GetObject"));
    trace.publish(TraceEvent::new(Mask(1), "PutObject"));
    tokio::task::yield_now().await;
    request.cancel();
    tokio::time::timeout(Duration::from_secs(1), tracker.wait()).await.unwrap();
    assert_eq!(rx.recv().await.unwrap(), b"{\"operation\":\"GetObject\"}\n");
    assert_eq!(rx.recv().await, None);
    assert_eq!(trace.subscribers(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_unencodable_event_ends_the_json_trace_and_frees_its_slot() {
    let trace = new::<TraceEvent, Mask>(1);
    let tracker = TaskTracker::new();
    let (tx, mut rx) = mpsc::channel(1);
    trace.subscribe_json(Mask(1), tx, CancellationToken::new(), SubscribeJSONOpts { filter: None, tracker: Some(tracker.clone()), byte_buffer: None }).unwrap();
    tracker.close();
    trace.publish(TraceEvent::new(Mask(1), "GetObject"));
    assert_eq!(rx.recv().await.unwrap(), b"{\"operation\":\"GetObject\"}\n");
    let mut event = TraceEvent::new(Mask(1), "PutObject");
    event.labels.insert(("bucket", "photos"), "request");
    trace.publish(event);
    tokio::time::timeout(Duration::from_secs(1), tracker.wait()).await.unwrap();
    assert_eq!(rx.recv().await, None);
    assert_eq!(trace.subscribers(), 0);
}

#[tokio::test(start_paused = true)]
async fn cancelling_an_idle_json_trace_closes_its_output_without_an_event() {
    let trace = new::<TraceEvent, Mask>(1);
    let tracker = TaskTracker::new();
    let request = CancellationToken::new();
    let (tx, mut rx) = mpsc::channel(1);
    let opts = SubscribeJSONOpts { filter: None, tracker: Some(tracker.clone()), byte_buffer: None };
    trace.subscribe_json(Mask(1), tx, request.clone(), opts).unwrap();
    assert_eq!(trace.subscribers(), 1);

    request.cancel();
    tracker.close();
    tokio::time::timeout(Duration::from_secs(1), tracker.wait()).await.unwrap();
    assert_eq!(rx.recv().await, None);
    assert_eq!(trace.subscribers(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_full_subscription_list_does_not_replace_the_active_event_receiver() {
    let trace = new::<TraceEvent, Mask>(1);
    let request = CancellationToken::new();
    let (first, mut out) = mpsc::channel(1);
    trace.subscribe(Mask(1), first, request.clone(), None).unwrap();

    let (second, mut rejected) = mpsc::channel(1);
    let error = trace.subscribe(Mask(1), second, CancellationToken::new(), None).unwrap_err();
    assert_eq!(error.to_string(), "the limit of `1` subscribers is reached");
    trace.publish(TraceEvent::new(Mask(1), "HeadObject"));
    assert_eq!(out.recv().await.unwrap().operation, "HeadObject");
    assert!(rejected.recv().await.is_none());
    request.cancel();
}

#[tokio::test]
async fn cancelling_a_blocked_forward_keeps_the_delivered_event_and_drops_the_pending_event() {
    use super::JSONPump;

    let trace = new::<TraceEvent, Mask>(1);
    let request = CancellationToken::new();
    let (input, rx) = mpsc::channel(1);
    let sub = trace.add_sub(&Mask(1), input, None).unwrap();
    let (out, mut consumer) = mpsc::channel(1);
    let pump = JSONPump {
        ps: trace.clone(), sub, rx, out, done: request.clone(),
        byte_buffer: Vec::new, _tracked: None,
    };
    let mut bytes = Vec::new();
    let first = TraceEvent::new(Mask(1), "GetObject");
    assert!(pump.forward(&mut bytes, &first).await);

    let next = TraceEvent::new(Mask(1), "PutObject");
    let forwarding = pump.forward(&mut bytes, &next);
    tokio::pin!(forwarding);
    assert!(futures::poll!(&mut forwarding).is_pending());
    request.cancel();
    assert!(!forwarding.await);
    assert_eq!(consumer.recv().await.unwrap(), b"{\"operation\":\"GetObject\"}\n");
    assert!(matches!(consumer.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    pump.cleanup();
}
