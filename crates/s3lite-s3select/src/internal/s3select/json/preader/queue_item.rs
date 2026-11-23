use parking_lot::Mutex as PMutex;
use crate::prelude::Error;
use crossbeam_channel::{Receiver, Sender};
use crate::internal::s3select::jstream;

// jstream::KVS needs Default for bpool::Pool<Vec<KVS>> only through Vec; nothing extra required.

/// queueItem is an item in the queue.
pub(crate) struct QueueItem {
    pub(super) input: PMutex<Option<Vec<u8>>>,                                // raw input sent to the worker
    pub(super) dst: (Sender<Vec<jstream::KVS>>, Receiver<Vec<jstream::KVS>>), // result of block decode
    pub(super) err: PMutex<Option<Error>>,                                    // any error encountered will be set here
}
