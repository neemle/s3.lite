use crate::internal::grid::connection::ContextDialer;
use crate::internal::grid::grid::{NetConn, connect_ws};
use crate::internal::grid::manager::{
    HttpHandlerFunc, HttpRequest, Manager, ManagerOptions, ROUTE_PATH, UpgradeFn, new_manager,
};
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use s3lite_ctx::Ctx;
use crate::internal::grid::debug::debug_msg::DebugMsg;

pub const DEBUG_SHUTDOWN: DebugMsg = DebugMsg(0);

pub const DEBUG_KILL_INBOUND: DebugMsg = DebugMsg(1);

pub const DEBUG_KILL_OUTBOUND: DebugMsg = DebugMsg(2);

pub const DEBUG_SET_CONN_PING_DURATION: DebugMsg = DebugMsg(4);

pub const DEBUG_SET_CLIENT_PING_DURATION: DebugMsg = DebugMsg(5);

pub const DEBUG_BLOCK_INBOUND_MESSAGES: DebugMsg = DebugMsg(8);
