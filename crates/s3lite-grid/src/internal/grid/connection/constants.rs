use std::time::Duration;
use crate::internal::grid::connection::State;

// MANUAL go:generate stringer -type=State -output=state_string.go -trimprefix=State $GOFILE

// StateUnconnected is the initial state of a connection.
// When the first message is sent it will attempt to connect.
pub(crate) const STATE_UNCONNECTED: State = 0;

// StateConnecting is the state from StateUnconnected while the connection is attempted to be established.
// After this connection will be StateConnected or StateConnectionError.
pub(crate) const STATE_CONNECTING: State = 1;

// StateConnected is the state when the connection has been established and is considered stable.
// If the connection is lost, state will switch to StateConnecting.
pub const STATE_CONNECTED: State = 2;

// StateConnectionError is the state once a connection attempt has been made, and it failed.
// The connection will remain in this stat until the connection has been successfully re-established.
pub(crate) const STATE_CONNECTION_ERROR: State = 3;

// StateShutdown is the state when the server has been shut down.
// This will not be used under normal operation.
pub(crate) const STATE_SHUTDOWN: State = 4;

// MaxDeadline is the maximum deadline allowed,
// Approx 49 days.
pub(crate) const MAX_DEADLINE: Duration = Duration::from_millis(u32::MAX as u64);

pub(crate) const DEFAULT_OUT_QUEUE: usize = 65535;

// kind of close to max open fds per user
pub(crate) const READ_BUFFER_SIZE: usize = 32 << 10;

// 32 KiB is the most optimal on Linux
pub(crate) const WRITE_BUFFER_SIZE: usize = 32 << 10;

// 32 KiB is the most optimal on Linux
pub const DEFAULT_DIAL_TIMEOUT: Duration = Duration::from_secs(2);

pub const CONN_PING_INTERVAL: Duration = Duration::from_secs(10);

pub const CONN_WRITE_TIMEOUT: Duration = Duration::from_secs(3);
