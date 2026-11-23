use tokio_util::task::TaskTracker;
use s3lite_kernel::domain::kernel::pubsub::{MASK_ALL, Mask, Maskable, Result, SubFilter, SubscribeJSONOpts, mask, new};
use base64::Engine as _;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// The message "poison" cannot be serialized: one type exercises every branch of the generic pump.
#[derive(Debug, Clone, PartialEq)]
struct Ev {
    kind: u64,
    msg: String,
}

impl Serialize for Ev {
    fn serialize<S: serde::Serializer>(&self, text: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        if self.msg == "poison" {
            return Err(serde::ser::Error::custom("cannot serialize"));
        }
        let mut state = text.serialize_struct("Ev", 2)?;
        state.serialize_field("kind", &self.kind)?;
        state.serialize_field("msg", &self.msg)?;
        state.end()
    }
}

impl Maskable for Ev {
    fn mask(&self) -> u64 {
        self.kind
    }
}

fn ev(kind: u64, message: &str) -> Ev {
    Ev { kind, msg: message.to_string() }
}

async fn eventually(what: &str, mut cond: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !cond() {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[test]
fn mask_bit_algebra() {
    let (mask, other_mask) = (Mask(0b0110), Mask(0b0011));
    assert_eq!(mask & other_mask, Mask(0b0010));
    assert_eq!(mask | other_mask, Mask(0b0111));
    let mut third_mask = Mask::default();
    third_mask |= mask;
    assert_eq!(third_mask, mask);
    assert!(Mask(0b0111).includes(Mask(0b0101)));
    assert!(!Mask(0b0101).includes(Mask(0b0111)));
    assert!(Mask(1).includes(Mask(0)), "every mask contains the empty mask");
    assert!(mask.overlaps(other_mask));
    assert!(!Mask(0b1000).overlaps(other_mask));
    assert!(!Mask(0).overlaps(MASK_ALL));
    assert!(Mask(8).single_type());
    assert!(!Mask(0).single_type());
    assert!(!Mask(3).single_type());
    assert_eq!(MASK_ALL.mask(), u64::MAX);
}

#[test]
fn mask_mutators() {
    let mut mask = Mask::default();
    mask.from_uint64(0b100);
    assert_eq!(mask, Mask(4));
    mask.merge(Mask(1));
    assert_eq!(mask, Mask(5));
    mask.merge(Mask(2));
    assert_eq!(mask, Mask(7));
    mask.set_if(false, Mask(8));
    assert_eq!(mask, Mask(7));
    mask.set_if(true, Mask(8));
    assert_eq!(mask, Mask(15));
}

#[tokio::test]
async fn publish_reaches_only_matching_subscribers() {
    let ps = new::<Ev, Mask>(0);
    let (tx_a, mut rx_a) = mpsc::channel(8);
    let (tx_b, mut rx_b) = mpsc::channel(8);
    let done = CancellationToken::new();
    ps.subscribe(Mask(0b01), tx_a, done.clone(), None).unwrap();
    ps.subscribe(Mask(0b10), tx_b, done.clone(), None).unwrap();
    assert_eq!(ps.subscribers(), 2);
    assert_eq!(ps.num_subscribers(Mask(0b01)), 2, "the count is global once the mask overlaps");
    assert_eq!(ps.num_subscribers(Mask(0b100)), 0, "nobody listens to that type");

    ps.publish(ev(0b01, "for a"));
    ps.publish(ev(0b10, "for b"));
    ps.publish(ev(0b100, "for nobody"));
    assert_eq!(rx_a.recv().await.unwrap().msg, "for a");
    assert_eq!(rx_b.recv().await.unwrap().msg, "for b");
    assert!(rx_a.try_recv().is_err());
    assert!(rx_b.try_recv().is_err());
    done.cancel();
}

#[tokio::test]
async fn filters_are_applied_per_subscriber() {
    let ps = new::<Ev, Mask>(0);
    let (sender, mut receiver) = mpsc::channel(8);
    let filter: SubFilter<Ev> = Some(Arc::new(|entry: &Ev| entry.msg.starts_with("keep")));
    ps.subscribe(MASK_ALL, sender, CancellationToken::new(), filter).unwrap();
    ps.publish(ev(1, "drop me"));
    ps.publish(ev(1, "keep me"));
    assert_eq!(receiver.recv().await.unwrap().msg, "keep me");
    assert!(receiver.try_recv().is_err());
}

#[tokio::test]
async fn a_full_subscriber_channel_drops_instead_of_blocking_the_publisher() {
    let ps = new::<Ev, Mask>(0);
    let (sender, mut receiver) = mpsc::channel(1);
    ps.subscribe(MASK_ALL, sender, CancellationToken::new(), None).unwrap();
    for i in 0..5 {
        ps.publish(ev(1, &format!("m{i}")));
    }
    assert_eq!(receiver.recv().await.unwrap().msg, "m0");
    assert!(receiver.try_recv().is_err(), "the rest was dropped");
}

#[tokio::test]
async fn cancelling_done_removes_the_subscriber_and_updates_the_type_mask() {
    let ps = new::<Ev, Mask>(0);
    let (tx_a, _rx_a) = mpsc::channel(1);
    let (tx_b, _rx_b) = mpsc::channel(1);
    let done_a = CancellationToken::new();
    ps.subscribe(Mask(0b01), tx_a, done_a.clone(), None).unwrap();
    ps.subscribe(Mask(0b10), tx_b, CancellationToken::new(), None).unwrap();
    assert_eq!(ps.num_subscribers(Mask(0b01)), 2);
    done_a.cancel();
    eventually("subscriber removed", || ps.subscribers() == 1).await;
    assert_eq!(ps.num_subscribers(Mask(0b01)), 0, "type 0b01 has no listener left");
    assert_eq!(ps.num_subscribers(Mask(0b10)), 1);
}

#[tokio::test]
async fn the_subscriber_limit_is_enforced_and_released() {
    let ps = new::<Ev, Mask>(1);
    let done = CancellationToken::new();
    let (tx1, _rx1) = mpsc::channel(1);
    ps.subscribe(MASK_ALL, tx1, done.clone(), None).unwrap();
    let (tx2, _rx2) = mpsc::channel(1);
    let error = ps.subscribe(MASK_ALL, tx2, CancellationToken::new(), None).unwrap_err();
    assert_eq!(error.to_string(), "the limit of `1` subscribers is reached");
    assert_eq!(ps.subscribers(), 1, "a refused subscription does not leak a slot");
    let (txj, _rxj) = mpsc::channel(1);
    let error = ps
        .subscribe_json(MASK_ALL, txj, CancellationToken::new(), SubscribeJSONOpts { filter: None, tracker: None, byte_buffer: None })
        .unwrap_err();
    assert!(error.to_string().contains("limit"));
    done.cancel();
    eventually("slot freed", || ps.subscribers() == 0).await;
    let (tx3, _rx3) = mpsc::channel(1);
    ps.subscribe(MASK_ALL, tx3, CancellationToken::new(), None).unwrap();
}

#[tokio::test]
async fn subscribe_json_pumps_newline_terminated_json_and_releases_the_tracker() {
    let ps = new::<Ev, Mask>(0);
    let (sender, mut receiver) = mpsc::channel(8);
    let done = CancellationToken::new();
    let tracker = TaskTracker::new();
    let filter: SubFilter<Ev> = Some(Arc::new(|entry: &Ev| entry.msg != "skip"));
    ps.subscribe_json(Mask(1), sender, done.clone(), SubscribeJSONOpts { filter, tracker: Some(tracker.clone()), byte_buffer: None }).unwrap();
    assert_eq!(ps.subscribers(), 1);
    ps.publish(ev(1, "skip"));
    ps.publish(ev(2, "other type"));
    ps.publish(ev(1, "hello"));
    let line = receiver.recv().await.unwrap();
    assert_eq!(String::from_utf8(line).unwrap(), "{\"kind\":1,\"msg\":\"hello\"}\n");
    done.cancel();
    eventually("pump stopped", || ps.subscribers() == 0).await;
    // the token taken at subscribe time was released at cleanup, so the closed tracker drains at once
    tracker.close();
    tracker.wait().await;
    assert!(tracker.is_empty());
}

#[tokio::test]
async fn subscribe_json_uses_the_configurable_buffer_source() {
    let ps = new::<Ev, Mask>(0);
    let (sender, mut receiver) = mpsc::channel(8);
    let done = CancellationToken::new();
    let big: fn() -> Vec<u8> = || Vec::with_capacity(16 * 1024);
    ps.subscribe_json(MASK_ALL, sender, done.clone(), SubscribeJSONOpts { filter: None, tracker: None, byte_buffer: Some(big) }).unwrap();
    ps.publish(ev(1, "x"));
    let line = receiver.recv().await.unwrap();
    assert!(line.capacity() >= 16 * 1024);
    assert_eq!(line, b"{\"kind\":1,\"msg\":\"x\"}\n");
    done.cancel();
}

#[tokio::test]
async fn subscribe_json_stops_when_an_item_cannot_be_serialized() {
    let ps = new::<Ev, Mask>(0);
    let (sender, mut receiver) = mpsc::channel(8);
    let tracker = TaskTracker::new();
    ps.subscribe_json(MASK_ALL, sender, CancellationToken::new(), SubscribeJSONOpts { filter: None, tracker: Some(tracker.clone()), byte_buffer: None }).unwrap();
    ps.publish(ev(1, "poison"));
    eventually("pump gave up", || ps.subscribers() == 0).await;
    assert!(receiver.try_recv().is_err());
    tracker.close();
    tracker.wait().await;
    assert!(tracker.is_empty());
}

#[tokio::test]
async fn subscribe_json_stops_when_done_fires_while_the_output_is_blocked() {
    let ps = new::<Ev, Mask>(0);
    let (sender, _rx_kept_full) = mpsc::channel(1);
    let done = CancellationToken::new();
    ps.subscribe_json(MASK_ALL, sender, done.clone(), SubscribeJSONOpts { filter: None, tracker: None, byte_buffer: None }).unwrap();
    // the first line fills the one-slot output, the second one blocks inside send
    ps.publish(ev(1, "a"));
    ps.publish(ev(1, "b"));
    tokio::time::sleep(Duration::from_millis(50)).await;
    done.cancel();
    eventually("pump unblocked by done", || ps.subscribers() == 0).await;
}
