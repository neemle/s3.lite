use crossbeam_channel::{Receiver, Sender};
use serde_json::Value;

// NOTE: Go `any` log entries are carried as serde_json::Value here.
// NOTE: Go `chan any` (with len/cap/select) -> crossbeam_channel pair.
pub(crate) type LogChan = (Sender<Value>, Receiver<Value>);
