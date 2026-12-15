//! What the targets share: replaying one event of the queue store and classifying a failure as "target offline".
use crate::internal::event;
use crate::internal::logger;
use crate::internal::store;
use crate::pkg::net as xnet;
use anyhow::{Error, Result};
use s3lite_ctx::Ctx;

/// A missing item is `None`, not an error. The last event key of a successful batch is sent at most once by the replay,
/// so such events do not exist any more and were already sent.
pub fn existing_only<T>(read: Result<T>) -> Result<Option<T>> {
    match read {
        Ok(value) => Ok(Some(value)),
        Err(error) if crate::pkg::os::is_not_exist(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reads the stored event of `key`, hands it to `send` and deletes it from the store once it went out; a key that no
/// longer exists is done. A failed read or send keeps the stored event.
pub fn deliver_stored(queue: &dyn store::Store<event::Event>, key: &store::Key, send: &dyn Fn(event::Event) -> Result<()>) -> Result<()> {
    existing_only(queue.get_value(key)).and_then(|stored| stored.map_or(Ok(()), |event_data| send(event_data).and_then(|()| queue.delete_key(key))))
}

/// The failure of a call to the target service: `NotConnected` (the target is offline, the event stays queued) when the
/// network or the host is down, the failure itself otherwise.
pub fn not_connected_if_down(error: Error) -> Error {
    if xnet::is_network_or_host_down(&error, false) { store::StoreError::NotConnected.into() } else { error }
}

/// The same for a service that refused the connection.
pub fn not_connected_if_refused(error: Error) -> Error {
    if xnet::is_conn_refused_err(&error) { store::StoreError::NotConnected.into() } else { error }
}

/// Logs (once) why a target could not start, unless the service just refused or reset the connection: that is the normal
/// "target offline" case, which the replay of the queue retries.
pub fn log_unless_offline(logger_once: &logger::LogOnce, id: &event::TargetID, error: &Error) {
    if !is_offline_error(error) {
        logger_once(&Ctx::background(), Some(error), &id.string(), &[]);
    }
}

/// Logs (once) the failure of a start only when the service refused or reset the connection; any other failure is for the
/// caller alone.
pub fn log_if_offline(logger_once: &logger::LogOnce, id: &event::TargetID, error: &Error) {
    if is_offline_error(error) {
        logger_once(&Ctx::background(), Some(error), &id.string(), &[]);
    }
}

/// Whether the service refused or reset the connection: it is not there, which is not worth a log line.
pub fn is_offline_error(error: &Error) -> bool {
    xnet::is_conn_refused_err(error) || xnet::is_conn_reset_err(error)
}

/// The failure of a database call: `NotConnected` when it means the connection is gone, the failure itself otherwise.
pub fn not_connected_if_conn_err(error: Error) -> Error {
    if super::is_conn_err(&error) { store::StoreError::NotConnected.into() } else { error }
}

#[cfg(test)]
#[path = "outcome_tests.rs"]
mod tests;
