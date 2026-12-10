use s3lite_ctx::Ctx;
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};

struct Waiting {
    ctx: Ctx,
    message: Vec<u8>,
    departure: Option<oneshot::Sender<()>>,
}

#[derive(Clone, Default)]
pub(crate) struct OutBacklog(Arc<parking_lot::Mutex<Option<VecDeque<Waiting>>>>);

impl OutBacklog {
    pub(crate) fn enqueue(&self, queue: &mpsc::Sender<Vec<u8>>, ctx: &Ctx, message: Vec<u8>) {
        let mut waiting = self.0.lock();
        if let Some(waiting) = waiting.as_mut() {
            waiting.push_back(Waiting { ctx: ctx.clone(), message, departure: None });
        } else if let Err(mpsc::error::TrySendError::Full(message)) = queue.try_send(message) {
            *waiting = Some(VecDeque::from([Waiting { ctx: ctx.clone(), message, departure: None }]));
            tokio::spawn(self.clone().drain(queue.clone()));
        }
    }

    pub(crate) async fn deliver(&self, queue: &mpsc::Sender<Vec<u8>>, ctx: &Ctx, message: Vec<u8>) {
        match self.join(ctx, message) {
            Ok(departed) => {
                let _ = departed.await;
            }
            Err(message) => {
                let _ = queue.send(message).await;
            }
        }
    }

    fn join(&self, ctx: &Ctx, message: Vec<u8>) -> Result<oneshot::Receiver<()>, Vec<u8>> {
        let mut waiting = self.0.lock();
        let Some(waiting) = waiting.as_mut() else {
            return Err(message);
        };
        let (departure, departed) = oneshot::channel();
        waiting.push_back(Waiting { ctx: ctx.clone(), message, departure: Some(departure) });
        Ok(departed)
    }

    fn next(&self) -> Option<Waiting> {
        let mut waiting = self.0.lock();
        let next = waiting.as_mut().and_then(VecDeque::pop_front);
        if next.is_none() {
            *waiting = None;
        }
        next
    }

    async fn drain(self, queue: mpsc::Sender<Vec<u8>>) {
        while let Some(next) = self.next() {
            tokio::select! {
                biased;
                () = next.ctx.cancelled() => {}
                _ = queue.send(next.message) => {}
            }
            drop(next.departure);
        }
    }
}
