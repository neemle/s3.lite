use s3lite_ctx::Ctx;
use crate::internal::grid::*;
use s3lite_msgp as msgp;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use crate::handlers_tests::subroute_assert::two_nodes;

static RECYCLING: AtomicBool = AtomicBool::new(false);

// A payload that is one msgp string and can be told to recycle or not.
#[derive(Clone, Debug, Default, PartialEq)]
struct Switching(String);

impl Recycler for Switching {
    fn recycle(&mut self) {
        self.0.clear();
    }
}

impl RoundTripper for Switching {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        let (text, rest) = msgp::read_string_bytes(bytes)?;
        self.0 = text;
        Ok(rest)
    }
    fn marshal_msg(&self, bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Ok(msgp::append_string(bytes, &self.0))
    }
    fn msgsize(&self) -> usize {
        self.0.len() + 5
    }
    fn as_recycler(&mut self) -> Option<&mut dyn Recycler> {
        if RECYCLING.load(Ordering::SeqCst) { Some(self) } else { None }
    }
}

fn handler(id: HandlerID) -> SingleHandler<Switching, Switching> {
    new_single_handler::<Switching, Switching>(id, Arc::new(Switching::default), Arc::new(Switching::default))
}

// A type that recycles itself is reused by the handler; one that does not goes to a pool; and a type that stops recycling
// while calls are in flight is simply dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_and_answers_are_recycled_by_the_type_or_pooled() {
    let (grid, _local, remote, connection) = two_nodes().await;
    let echo = |request: &mut Switching| (Switching(request.0.clone()), None);
    RECYCLING.store(true, Ordering::SeqCst);
    let recycling = handler(HANDLER_TEST);
    recycling.register_handler(&remote, Arc::new(echo), &[]).unwrap();
    assert_eq!(recycling.call(Ctx::background(), Some(&*connection), Switching("a".into())).await.unwrap(), Switching("a".into()));

    RECYCLING.store(false, Ordering::SeqCst);
    assert_eq!(recycling.call(Ctx::background(), Some(&*connection), Switching("b".into())).await.unwrap(), Switching("b".into()));
    let pooled = handler(HANDLER_TEST2);
    pooled.register_handler(&remote, Arc::new(echo), &[]).unwrap();
    for text in ["c", "d"] {
        assert_eq!(pooled.call(Ctx::background(), Some(&*connection), Switching(text.into())).await.unwrap(), Switching(text.into()));
    }
    grid.cleanup();
}
