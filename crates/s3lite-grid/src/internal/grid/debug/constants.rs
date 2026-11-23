use crate::internal::grid::debug::DebugMsg;

pub const DEBUG_SHUTDOWN: DebugMsg = DebugMsg(0);

pub const DEBUG_KILL_INBOUND: DebugMsg = DebugMsg(1);

pub const DEBUG_KILL_OUTBOUND: DebugMsg = DebugMsg(2);

pub const DEBUG_SET_CONN_PING_DURATION: DebugMsg = DebugMsg(4);

pub const DEBUG_SET_CLIENT_PING_DURATION: DebugMsg = DebugMsg(5);

pub const DEBUG_BLOCK_INBOUND_MESSAGES: DebugMsg = DebugMsg(8);
