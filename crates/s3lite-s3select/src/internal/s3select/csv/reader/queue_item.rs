use parking_lot::Mutex as PMutex;
use crate::prelude::Error;
use crossbeam_channel::{Receiver, Sender};

/// queueItem is an item in the queue.
pub(crate) struct QueueItem {
    pub(super) input: PMutex<Option<Vec<u8>>>,               // raw input sent to the worker
    pub(super) dst: (Sender<Vec<Vec<String>>>, Receiver<Vec<Vec<String>>>), // result of block decode
    pub(super) err: PMutex<Option<Error>>,                   // any error encountered will be set here
}
