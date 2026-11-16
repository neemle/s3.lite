//! The console server handle: the console is an inbound adapter (crate `s3lite-console`), so its global lives with the root.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use std::sync::Arc;

pub type ConsoleServer = s3lite_console::shims::console::api::Server;

pub static globalConsoleSrv: Svc<ConsoleServer> = Svc::new();

pub fn newConsoleServerFn() -> Option<Arc<ConsoleServer>> {
    let _g = app().infra.obj_layer_mutex.read();
    globalConsoleSrv.read().clone()
}

pub fn setConsoleSrv(srv: Option<Arc<ConsoleServer>>) {
    let _g = app().infra.obj_layer_mutex.write();
    *globalConsoleSrv.write() = srv;
}
