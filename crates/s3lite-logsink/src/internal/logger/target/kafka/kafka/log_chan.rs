use crossbeam_channel::{Receiver, Sender};
use serde_json::Value;

// NOTE: Go `any` log entries are carried as serde_json::Value here.
pub(crate) type LogChan = (Sender<Value>, Receiver<Value>);
