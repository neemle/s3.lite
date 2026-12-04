use s3lite_logger::internal::store::Store;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::{event, logger, store};
use std::io::{Read, Write};
use std::path::Path;
use crate::internal::event::target::nsq::MAX_RESPONSE_FRAME;
use crate::internal::event::target::nsq::NSQArgs;
#[cfg(feature = "nsq")]
use crate::internal::event::target::nsq::NSQTarget;

#[cfg(all(test, feature = "nsq"))]
#[path = "nsq_reply_tests.rs"]
mod tests;

// Any connection of the producer; the exchange is one function for all of them, so it is measured and tested as one.
#[cfg(feature = "nsq")]
pub(super) trait Wire: Read + Write {}

#[cfg(feature = "nsq")]
impl<T: Read + Write> Wire for T {}

#[cfg(feature = "nsq")]
pub(super) fn publish_message(stream: &mut dyn Wire, topic: &str, body: &[u8]) -> std::io::Result<Result<()>> {
    let mut buffer = format!("PUB {topic}\n").into_bytes();
    buffer.extend_from_slice(&(body.len() as u32).to_be_bytes());
    buffer.extend_from_slice(body);
    stream.write_all(&buffer)?;
    read_reply(stream)
}

// The answer to a PUB: a frame of size(4) frameType(4) data. The outer error is the connection failing, the inner one the
// error frame of the server.
#[cfg(feature = "nsq")]
pub(super) fn read_reply(stream: &mut dyn Wire) -> std::io::Result<Result<()>> {
    loop {
        let mut field = [0u8; 4];
        stream.read_exact(&mut field)?;
        let size = u32::from_be_bytes(field) as usize;
        if size < field.len() {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "nsq: response frame too small"));
        }
        // The frame size is the server's claim. Allocate space only as bytes arrive.
        if size > MAX_RESPONSE_FRAME {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "nsq: response frame too large"));
        }
        stream.read_exact(&mut field)?;
        let frame_type = u32::from_be_bytes(field);
        let data = s3lite_rt::bounded::read_exact_vec(stream, size - field.len())?;
        if frame_type == 0 && data == b"_heartbeat_" {
            stream.write_all(b"NOP\n")?;
            continue;
        }
        return Ok(if frame_type == 1 {
            Err(anyhow!("{}", String::from_utf8_lossy(&data)))
        } else {
            Ok(())
        });
    }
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
