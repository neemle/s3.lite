use anyhow::Error;
use tokio::sync::mpsc;

// Go chan error with close semantics (sender side may be closed once)
pub struct HealDoneCh {
    pub tx: parking_lot::Mutex<Option<mpsc::Sender<Option<Error>>>>,
    pub rx: tokio::sync::Mutex<mpsc::Receiver<Option<Error>>>,
}
