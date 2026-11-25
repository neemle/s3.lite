//! Typed handlers over one payload type that can fail on either side, so that one instance of the generic handler code meets
//! every outcome: a request or a response that cannot be written ("unwritable"), one that cannot be read ("unreadable"), and
//! the ones that work.
use crate::handlers_tests::subroute_assert::two_nodes;
use crate::internal::grid::*;
use s3lite_ctx::Ctx;
use s3lite_msgp as msgp;
use std::sync::Arc;
use tokio::sync::mpsc;

/// A payload that is one msgp string; the texts `unwritable` and `unreadable` fail when written and when read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Flaky(pub(super) String);

impl RoundTripper for Flaky {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        let (text, rest) = msgp::read_string_bytes(bytes)?;
        if text == "unreadable" {
            return Err(anyhow::anyhow!("cannot be read"));
        }
        self.0 = text;
        Ok(rest)
    }
    fn marshal_msg(&self, bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        if self.0 == "unwritable" {
            return Err(anyhow::anyhow!("cannot be written"));
        }
        Ok(msgp::append_string(bytes, &self.0))
    }
    fn msgsize(&self) -> usize {
        self.0.len() + 5
    }
}

fn flaky(text: &str) -> Flaky {
    Flaky(text.to_string())
}

fn single(shared_response: bool, pooled_requests: bool) -> SingleHandler<Flaky, Flaky> {
    let handler = new_single_handler::<Flaky, Flaky>(HANDLER_TEST, Arc::new(Flaky::default), Arc::new(Flaky::default)).allow_call_request_pool(pooled_requests);
    if shared_response { handler.with_shared_response() } else { handler }
}

// One call site of each way to read a typed stream: the generic code of the stream is compiled once per call site, so every
// outcome is read through these two.
async fn read_all(stream: &mut TypedStream<Flaky>) -> anyhow::Result<Vec<Flaky>> {
    let mut seen = vec![];
    stream.results(|response| { seen.push(response); Ok(()) }).await.map(|_| seen)
}

async fn read_all_async(stream: &mut TypedStream<Flaky>) -> anyhow::Result<Vec<Flaky>> {
    let mut seen = vec![];
    stream.results_async(|response| { seen.push(response); async { Ok(()) } }).await.map(|_| seen)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_typed_single_call_meets_every_outcome_of_both_sides() {
    let (grid, _local, remote, connection) = two_nodes().await;
    // the answer depends on the request: an error of the handler, an answer that cannot be written, one the caller cannot read
    single(false, false)
        .register_handler(
            &remote,
            Arc::new(|request: &mut Flaky| match request.0.as_str() {
                "fail" => (Flaky::default(), Some(RemoteErr("handler said no".to_string()))),
                "answer unwritable" => (flaky("unwritable"), None),
                "answer unreadable" => (flaky("unreadable"), None),
                other => (flaky(&format!("hello {other}")), None),
            }),
            &[],
        )
        .unwrap();
    for handler in [single(false, false), single(true, true), single(false, true), single(true, false)] {
        let reply = handler.call(Ctx::background(), Some(&*connection), flaky("grid")).await.unwrap();
        assert_eq!(reply, flaky("hello grid"));
        handler.put_response(reply);

        let error = handler.call(Ctx::background(), Some(&*connection), flaky("fail")).await.unwrap_err();
        assert_eq!(is_remote_err(&error), Some(RemoteErr("handler said no".to_string())));
        // the handler's answer cannot be written: the caller is told why
        let error = handler.call(Ctx::background(), Some(&*connection), flaky("answer unwritable")).await.unwrap_err();
        assert_eq!(is_remote_err(&error), Some(RemoteErr("cannot be written".to_string())));
        // the server cannot read the request
        let error = handler.call(Ctx::background(), Some(&*connection), flaky("unreadable")).await.unwrap_err();
        assert_eq!(is_remote_err(&error), Some(RemoteErr("cannot be read".to_string())));
        // the caller cannot write the request, and cannot read the answer
        let error = handler.call(Ctx::background(), Some(&*connection), flaky("unwritable")).await.unwrap_err();
        assert_eq!(error.to_string(), "cannot be written");
        let error = handler.call(Ctx::background(), Some(&*connection), flaky("answer unreadable")).await.unwrap_err();
        assert_eq!(error.to_string(), "cannot be read");
        // no connection
        let error = handler.call(Ctx::background(), None, flaky("x")).await.unwrap_err();
        assert_eq!(error.to_string(), ERR_DISCONNECTED.to_string());
    }
    // a caller that wants no error without a connection gets an empty answer
    let lenient = single(false, false).ignore_nil_conn();
    assert_eq!(lenient.call(Ctx::background(), None, flaky("x")).await.unwrap(), Flaky::default());
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_typed_stream_meets_every_outcome_of_both_sides() {
    let (grid, local, remote, connection) = two_nodes().await;
    for shared in [false, true] {
        let handler = {
            let handler = new_stream::<Flaky, Flaky>(HANDLER_TEST, Arc::new(Flaky::default), Arc::new(Flaky::default));
            if shared { handler.with_shared_response() } else { handler }
        };
        let serve: Arc<dyn Fn(Ctx, Flaky, mpsc::Sender<Flaky>) -> futures::future::BoxFuture<'static, Option<RemoteErr>> + Send + Sync> =
            Arc::new(|_ctx: Ctx, payload: Flaky, out: mpsc::Sender<Flaky>| {
                Box::pin(async move {
                    match payload.0.as_str() {
                        "two answers" => {
                            let _ = out.send(flaky("first")).await;
                            let _ = out.send(flaky("second")).await;
                            None
                        }
                        "answer unwritable" => {
                            let _ = out.send(flaky("unwritable")).await;
                            None
                        }
                        "answer unreadable" => {
                            let _ = out.send(flaky("unreadable")).await;
                            None
                        }
                        _ => Some(RemoteErr("handler said no".to_string())),
                    }
                })
            });
        // the caller needs the registration as well: it takes the capacities from its own manager
        handler.register(&remote, serve.clone(), &[]).unwrap();
        handler.register(&local, serve, &[]).unwrap();

        let mut stream = handler.call(Ctx::background(), Some(&*connection), flaky("two answers")).await.unwrap();
        assert_eq!(read_all(&mut stream).await.unwrap(), vec![flaky("first"), flaky("second")]);
        // the same through the async callback
        let mut stream = handler.call(Ctx::background(), Some(&*connection), flaky("two answers")).await.unwrap();
        assert_eq!(read_all_async(&mut stream).await.unwrap().len(), 2);

        // a response the server cannot write arrives as an empty message the caller cannot read
        let mut stream = handler.call(Ctx::background(), Some(&*connection), flaky("answer unwritable")).await.unwrap();
        assert!(read_all(&mut stream).await.is_err());
        // a response the caller cannot read
        let mut stream = handler.call(Ctx::background(), Some(&*connection), flaky("answer unreadable")).await.unwrap();
        assert_eq!(read_all(&mut stream).await.unwrap_err().to_string(), "cannot be read");
        let mut stream = handler.call(Ctx::background(), Some(&*connection), flaky("answer unreadable")).await.unwrap();
        assert_eq!(read_all_async(&mut stream).await.unwrap_err().to_string(), "cannot be read");
        // an error of the handler
        let mut stream = handler.call(Ctx::background(), Some(&*connection), flaky("anything else")).await.unwrap();
        let error = read_all(&mut stream).await.unwrap_err();
        assert_eq!(is_remote_err(&error), Some(RemoteErr("handler said no".to_string())));
        // the server cannot read the payload
        let mut stream = handler.call(Ctx::background(), Some(&*connection), flaky("unreadable")).await.unwrap();
        let error = read_all(&mut stream).await.unwrap_err();
        assert_eq!(is_remote_err(&error), Some(RemoteErr("cannot be read".to_string())));

        // the caller cannot write the payload, has no connection, or asks for a stream it never registered
        assert_eq!(handler.call(Ctx::background(), Some(&*connection), flaky("unwritable")).await.err().unwrap().to_string(), "cannot be written");
        assert_eq!(handler.call(Ctx::background(), None, flaky("x")).await.err().unwrap().to_string(), ERR_DISCONNECTED.to_string());
        let unregistered = new_stream::<Flaky, Flaky>(HANDLER_TEST2, Arc::new(Flaky::default), Arc::new(Flaky::default));
        assert!(unregistered.call(Ctx::background(), Some(&*connection), flaky("x")).await.is_err());
    }
    grid.cleanup();
}
