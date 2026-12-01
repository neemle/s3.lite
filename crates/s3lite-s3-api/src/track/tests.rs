use super::*;
use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Body as _;
use std::collections::VecDeque;

/// A body that hands out a scripted sequence of frames, with a number of `Pending` polls in front.
struct Scripted {
    frames: VecDeque<Result<Frame<Bytes>, axum::Error>>,
    pending: usize,
    last: bool,
}

impl Scripted {
    fn new(frames: Vec<Result<Frame<Bytes>, axum::Error>>) -> Scripted {
        Scripted { frames: frames.into(), pending: 0, last: false }
    }
}

impl hyper::body::Body for Scripted {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        if self.pending > 0 {
            self.pending -= 1;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        match self.frames.pop_front() {
            Some(frame) => Poll::Ready(Some(frame)),
            None => {
                self.last = true;
                Poll::Ready(None)
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.last
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.frames.len() as u64)
    }
}

fn data(text: &str) -> Result<Frame<Bytes>, axum::Error> {
    Ok(Frame::data(Bytes::copy_from_slice(text.as_bytes())))
}

#[tokio::test]
async fn the_data_of_the_body_is_counted_and_the_closing_work_runs_once() {
    let tally = Arc::new(Tally::default());
    let since = Instant::now();
    let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hook = {
        let done = done.clone();
        Box::new(move || {
            done.fetch_add(1, Ordering::SeqCst);
        }) as Done
    };
    let mut counted = Body::new(CountBody { inner: Body::new(Scripted::new(vec![data("hello"), data("!")])), tally: tally.clone(), since, done: Some(hook) });

    let mut seen = Vec::new();
    while let Some(frame) = counted.frame().await {
        seen.push(frame.expect("a frame"));
    }
    assert_eq!(tally.bytes(), 6, "both data frames passed the counter");
    assert!(tally.first().is_some(), "the time of the first byte is known");
    assert_eq!(done.load(Ordering::SeqCst), 1, "the closing work ran once, at the end of the body");
    assert_eq!(seen.len(), 2, "the frames are handed to the caller untouched");
    assert!(counted.is_end_stream(), "the end of the inner body is the end of the counted one");
    assert_eq!(counted.size_hint().exact(), Some(0));
}

#[tokio::test]
async fn a_pending_poll_neither_counts_nor_finishes_the_call() {
    let tally = Arc::new(Tally::default());
    let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hook = {
        let done = done.clone();
        Box::new(move || {
            done.fetch_add(1, Ordering::SeqCst);
        }) as Done
    };
    let inner = Scripted { frames: VecDeque::from(vec![data("cat")]), pending: 3, last: false };
    let counted = Body::new(CountBody { inner: Body::new(inner), tally: tally.clone(), since: Instant::now(), done: Some(hook) });
    assert_eq!(counted.collect().await.expect("the body").to_bytes(), Bytes::from_static(b"cat"));
    assert_eq!(tally.bytes(), 3);
    assert_eq!(done.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn trailers_are_not_bytes_and_an_error_ends_the_counting() {
    let trailers = || Ok(Frame::trailers(http::HeaderMap::new()));
    let broken = || Err(axum::Error::new(std::io::Error::other("the client went away")));
    let tally = Arc::new(Tally::default());
    let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hook = {
        let done = done.clone();
        Box::new(move || {
            done.fetch_add(1, Ordering::SeqCst);
        }) as Done
    };
    let counted = Body::new(CountBody {
        inner: Body::new(Scripted::new(vec![data("hello"), trailers(), broken()])),
        tally: tally.clone(),
        since: Instant::now(),
        done: Some(hook),
    });
    let error = counted.collect().await.err().expect("the error reaches the caller");
    assert!(format!("{error}").contains("went away"), "{error}");
    assert_eq!(tally.bytes(), 5, "only the data frame counted");
    assert_eq!(done.load(Ordering::SeqCst), 1, "a failed body closes the call too");
}

#[test]
fn a_body_that_is_dropped_without_being_read_still_closes_the_call_once() {
    let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hook = {
        let done = done.clone();
        Box::new(move || {
            done.fetch_add(1, Ordering::SeqCst);
        }) as Done
    };
    let counted = Body::new(CountBody { inner: Body::empty(), tally: Arc::new(Tally::default()), since: Instant::now(), done: Some(hook) });
    drop(counted);
    assert_eq!(done.load(Ordering::SeqCst), 1, "a client that went away ends the call");
}

#[tokio::test]
async fn a_body_without_a_closing_hook_and_without_any_data_is_counted_as_empty() {
    let tally = Arc::new(Tally::default());
    let counted = count(Body::new(Scripted::new(Vec::new())), tally.clone(), Instant::now(), None);
    assert_eq!(counted.collect().await.expect("the empty body").to_bytes().len(), 0);
    assert_eq!(tally.bytes(), 0);
    assert_eq!(tally.first(), None, "no first byte: the call produced nothing");
}

#[test]
fn the_tally_keeps_the_time_of_the_first_byte_and_adds_the_rest() {
    let tally = Tally::default();
    assert_eq!(tally.bytes(), 0);
    assert_eq!(tally.first(), None);
    let since = Instant::now();
    std::thread::sleep(Duration::from_millis(20));
    tally.add(7, since);
    tally.add(3, since);
    assert_eq!(tally.bytes(), 10);
    let first = tally.first().expect("the first byte has a time");
    assert!(first >= Duration::from_millis(20), "the first frame is measured from the start of the body, not from the last one: {first:?}");
    assert!(first < Duration::from_secs(30), "{first:?}");
}