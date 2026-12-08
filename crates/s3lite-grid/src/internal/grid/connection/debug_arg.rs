use std::time::Duration;

// Arguments to debugMsg
#[derive(Clone)]
pub enum DebugArg {
    Duration(Duration),
    Chan(tokio::sync::watch::Receiver<bool>),
}
