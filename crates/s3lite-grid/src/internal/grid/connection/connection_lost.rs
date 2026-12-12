use super::constants::{STATE_CONNECTED, STATE_CONNECTION_ERROR};
use super::{err_disconnected, ConnHandle, Connection};
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;

/// A task that is aborted when its owner is done with it or is dropped.
pub(super) struct AbortOnDrop(pub tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What ends with the write loop of a connection, also when the future running it is dropped.
pub(super) struct LostOnDrop<'a> {
    pub connection: &'a Connection,
    pub ctx: Ctx,
    pub closer: ConnHandle,
}

impl Drop for LostOnDrop<'_> {
    fn drop(&mut self) {
        self.ctx.cancel_with_cause(Some(err_disconnected()));
        {
            let connection = self.connection;
            let _l = connection.conn_change_l.lock();
            if connection.state.compare_exchange(STATE_CONNECTED, STATE_CONNECTION_ERROR, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                // the monitor of the connection ends on this
                connection.conn_change.notify_waiters();
            }
            connection.disconnected();
        }
        self.closer.close();
    }
}
