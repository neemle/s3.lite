
/// The signal that makes a certificate manager reload (`Watch`, `ReloadOnSignal`).
pub const SIGHUP: i32 = 1;

/// set once a certs.Manager listens to SIGHUP (reloads the certificates): the signal must not end the process then.
pub(super) static SIGHUP_RELOADS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
