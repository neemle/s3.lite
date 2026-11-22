//! Items lowered out of `cmd/service` so that the crates form a DAG (services split, phase A).

use serde::Deserialize;
use serde::Serialize;
use crate::cmd::ServiceSignal::ServiceFreeze;
use crate::cmd::ServiceSignal::ServiceReloadDynamic;
use crate::cmd::ServiceSignal::ServiceRestart;
use crate::cmd::ServiceSignal::ServiceStop;
use crate::cmd::ServiceSignal::ServiceUnFreeze;
use ServiceSignal::*;

// Type of service signals currently supported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(i64)]
#[serde(rename = "serviceSignal")]
pub enum ServiceSignal {
    #[serde(rename = "serviceRestart")]
    #[default]
    ServiceRestart = 0, // Restarts the server.
    #[serde(rename = "serviceStop")]
    ServiceStop,        // Stops the server.
    #[serde(rename = "serviceReloadDynamic")]
    ServiceReloadDynamic, // Reload dynamic config values.
    #[serde(rename = "serviceFreeze")]
    ServiceFreeze,      // Freeze all S3 API calls.
    #[serde(rename = "serviceUnFreeze")]
    ServiceUnFreeze,    // Un-Freeze previously frozen S3 API calls.
    // Add new service requests here.
}

// Global service signal channel.
// (Go: make(chan serviceSignal) -- unbuffered; send/recv wrapper over a tokio mpsc channel)
pub struct ServiceSignalCh {
    pub tx: tokio::sync::mpsc::Sender<ServiceSignal>,
    pub rx: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<ServiceSignal>>,
}

impl ServiceSignalCh {
    pub async fn send(&self, s: ServiceSignal) -> std::result::Result<(), tokio::sync::mpsc::error::SendError<ServiceSignal>> {
        self.tx.send(s).await
    }

    pub async fn recv(&self) -> Option<ServiceSignal> {
        self.rx.lock().await.recv().await
    }
}
