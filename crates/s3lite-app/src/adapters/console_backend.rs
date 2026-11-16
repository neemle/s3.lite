//! The console server shim lives in `s3lite-console`; this file adds the three constructors that adapt the root's
//! process-wide state (object layer, root credentials, IAM system, listener) to the console's ports.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::App;
use s3lite_api::cmd::*;
use crate::adapters::console_iam as console_objects;
use s3lite_console::console::{ConsoleBackend, IamBackend};
use s3lite_console::env::ConsoleEnv;
use s3lite_console::console::server_port::ServerApi;
use s3lite_kernel::domain::kernel::global_context::GlobalContext;
use std::sync::Arc;

pub use s3lite_console::shims::consoleapi::*;

/// NewObjectLayerBackend adapts the global object layer and the root credentials to the console's backend port.
pub fn NewObjectLayerBackend(app: App, env: Arc<dyn ConsoleEnv>) -> Arc<dyn ConsoleBackend> {
    let objects: console_objects::ObjectLayerFn = Arc::new(|| newObjectLayerFn());
    let creds: console_objects::CredsFn = Arc::new(|| {
        let c = app.iam.active_cred.read();
        (c.AccessKey.clone(), c.SecretKey.clone())
    });
    let endpoint = app.rt.srv_endpoint.read().clone();
    Arc::new(console_objects::ObjectLayerBackend::new(objects, creds, endpoint, GlobalContext.clone(), env))
}

/// NewIamBackend adapts the server's IAM system to the console's IAM port.
pub fn NewIamBackend(app: App) -> Arc<dyn IamBackend> {
    Arc::new(console_objects::IamSysBackend::new(&app.iam, GlobalContext.clone()))
}

/// NewServerApi adapts the server's own listener to the console's server API port: the console calls the admin
/// and S3 APIs with the credentials of the logged-in user, like the Go console.
pub fn NewServerApi(app: App) -> Arc<dyn ServerApi> {
    let listener: console_objects::ListenerFn = Arc::new(|| {
        let host = app.rt.srv_host.read().clone();
        let host = if host.is_empty() || host == "0.0.0.0" || host == "::" { "127.0.0.1".to_string() } else { host };
        let host = if host.contains(':') && !host.starts_with('[') { format!("[{}]", host) } else { host };
        console_objects::Listener {
            host_port: format!("{}:{}", host, app.rt.srv_port.read().clone()),
            secure: app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst),
            region: app.cfg.site.read().region.clone(),
        }
    });
    Arc::new(console_objects::Loopback::new(listener))
}
