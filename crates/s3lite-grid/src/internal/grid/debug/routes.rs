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

pub(super) type Routes = Arc<parking_lot::Mutex<HashMap<String, HttpHandlerFunc>>>;
