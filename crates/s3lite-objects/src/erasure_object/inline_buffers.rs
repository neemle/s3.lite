use crate::prelude::Arc;
use crate::prelude::Mutex;

pub(super) type InlineBuffers = Vec<Option<Arc<Mutex<Vec<u8>>>>>;
