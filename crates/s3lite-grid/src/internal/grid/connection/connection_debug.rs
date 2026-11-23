use std::time::Duration;
use crate::internal::grid::connection::grid_log::duration_arg;
use crate::internal::grid::connection::Connection;
use crate::internal::grid::connection::DebugArg;

impl Connection {
// Closes the connection the remote dialled (inbound) or the one this side dialled.
    pub(super) fn debug_kill_conn(&self, inbound: bool) {
        let connection_state = self.conn_mu.lock();
        let connection = if inbound { &connection_state.debug_in_conn } else { &connection_state.debug_out_conn };
        if let Some(connection) = connection {
            connection.close();
        }
    }

pub(super) fn debug_set_conn_ping(&self, args: &[DebugArg]) {
        let mut connection_state = self.conn_mu.lock();
        connection_state.conn_ping_interval = duration_arg(args);
        if connection_state.conn_ping_interval < Duration::from_secs(1) {
            panic!("CONN ping interval too low");
        }
    }
}
