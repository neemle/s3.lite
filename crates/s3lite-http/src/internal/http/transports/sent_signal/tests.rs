use super::SentSignal;
use bytes::Bytes;
use http_body_util::{BodyExt, StreamBody};
use hyper::body::{Body, Frame};
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use std::pin::Pin;

fn body(items: Vec<std::io::Result<Frame<Bytes>>>) -> ReqBody {
    StreamBody::new(futures::stream::iter(items)).boxed_unsync()
}

async fn next(signal: &mut SentSignal) -> Option<std::io::Result<Frame<Bytes>>> {
    std::future::poll_fn(|cx| Pin::new(&mut *signal).poll_frame(cx)).await
}

#[tokio::test]
async fn the_signal_fires_when_the_body_has_been_read_to_its_end_and_only_once() {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let mut signal = SentSignal::new(body(vec![Ok(Frame::data(Bytes::from("abc")))]), sender);
    assert!(next(&mut signal).await.unwrap().is_ok());
    assert!(next(&mut signal).await.is_none());
    assert!(next(&mut signal).await.is_none(), "asking again after the end has no signal left to send");
    receiver.await.unwrap();
}

#[tokio::test]
async fn the_signal_fires_when_the_body_fails() {
    let (sender, mut receiver) = tokio::sync::oneshot::channel();
    let signal = SentSignal::new(body(vec![Err(std::io::Error::other("body failed"))]), sender);
    assert_eq!(signal.collect().await.err().unwrap().to_string(), "body failed");
    assert!(receiver.try_recv().is_ok());
}

#[tokio::test]
async fn the_signal_fires_when_the_body_is_dropped_unread() {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let signal = SentSignal::new(body(vec![Ok(Frame::data(Bytes::from("abc")))]), sender);
    assert!(!signal.is_end_stream());
    assert_eq!(signal.size_hint().lower(), 0);
    drop(signal);
    receiver.await.unwrap();
}
