use s3lite_logger::internal::store::Store;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::{event, logger, store};
use std::io::Read;
use std::path::Path;
use crate::internal::event::target::nsq::MAX_RESPONSE_FRAME;
use crate::internal::event::target::nsq::NSQArgs;
#[cfg(feature = "nsq")]
use crate::internal::event::target::nsq::NSQTarget;

#[cfg(all(test, feature = "nsq"))]
#[path = "nsq_reply_tests.rs"]
mod tests;

// The answer to a PUB: a frame of size(4) frameType(4) data. The outer error is the connection failing, the inner one the
// error frame of the server.
#[cfg(feature = "nsq")]
pub(super) fn read_reply(stream: &mut dyn Read) -> std::io::Result<Result<()>> {
    let mut header = [0u8; 8];
    stream.read_exact(&mut header).and_then(|()| {
        let size = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let frame_type = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
        // the frame size is the server's claim: bounded, and the buffer grows only as bytes arrive
        if size > MAX_RESPONSE_FRAME {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "nsq: response frame too large"));
        }
        s3lite_rt::bounded::read_exact_vec(stream, size.saturating_sub(4)).map(|data| if frame_type == 1 { Err(anyhow!("E_{}", String::from_utf8_lossy(&data))) } else { Ok(()) })
    })
}

// NewNSQTarget - creates new NSQ target.
#[cfg(feature = "nsq")]
pub fn new_nsq_target(id: &str, args: NSQArgs, logger_once: logger::LogOnce) -> Result<Arc<NSQTarget>> {
    let mut queue_store: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.queue_dir != "" {
        let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-nsq-", id));
        let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
        if let Err(error) = qs.open() {
            return Err(anyhow!("unable to initialize the queue store of NSQ `{id}`: {error}"));
        }
        queue_store = Some(Arc::new(qs));
    }

    let target = Arc::new(NSQTarget::new(id, args, logger_once, queue_store));

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}
