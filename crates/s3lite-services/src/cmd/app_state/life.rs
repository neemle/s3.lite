//! AppState context `life`: HTTP server handle, signal channels, service freeze gate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use parking_lot::{Mutex as PLMutex, RwLock as PLRwLock};
use std::sync::atomic::{AtomicI32, AtomicI64, AtomicU64, AtomicBool};
use crate::internal::http as xhttp;

s3lite_state::state_struct! {
    /// HTTP server handle, signal channels, service freeze gate.
    pub struct LifeState {
        /// Was `static globalHTTPServer`.
        pub http_server: Svc<xhttp::Server> = Svc::new();
        /// Was `static globalHTTPServerErrorCh`.
        pub http_server_error_ch: Lazy<(tokio::sync::mpsc::UnboundedSender<Error>, tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<Error>>)> = Lazy::new(|| {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (tx, tokio::sync::Mutex::new(rx))
});
        /// Was `static globalOSSignalCh`.
        pub os_signal_ch: Lazy<(tokio::sync::mpsc::Sender<i32>, tokio::sync::Mutex<tokio::sync::mpsc::Receiver<i32>>)> = Lazy::new(|| {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    (tx, tokio::sync::Mutex::new(rx))
});
        /// handles service freeze or un-freeze S3 API calls.
        /// Was `static globalServiceFreeze`.
        pub service_freeze: Svc<dyn std::any::Any + Send + Sync> = Svc::new();
        /// Only needed for tracking
        /// Was `static globalServiceFreezeCnt`.
        pub service_freeze_cnt: AtomicI32 = AtomicI32::new(0);
        /// Was `static globalServiceFreezeMu`.
        pub service_freeze_mu: PLMutex<()> = PLMutex::new(());
        /// Was `static globalServiceSignalCh`.
        pub service_signal_ch: Lazy<serviceSignalCh> = Lazy::new(|| {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    serviceSignalCh { tx, rx: tokio::sync::Mutex::new(rx) }
});
    }
}
