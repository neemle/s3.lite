use crate::cmd::*;

// adminAPIHandlers provides HTTP handlers for s3.lite admin API.
#[derive(Clone, Copy)]
pub struct AdminAPIHandlers {
    /// The process state the admin handlers read (an explicit dependency, not a process-wide accessor).
    pub app: &'static AppState,
    /// The ports of the node facts and the configuration snapshots this handler set reads (DOS-106).
    pub host: HostPorts<'static>,
}

impl AdminAPIHandlers {
/// The handler set over a process state (the ports are taken from it once).
    pub fn of(app: &'static AppState) -> Self {
        Self { app, host: app.host_ports() }
    }
}

impl AdminAPIHandlers {
/// What authentication and authorization read: the IAM and configuration state of this handler set.
    pub fn auth(&self) -> AuthCtx<'static> {
        AuthCtx::of(self.app)
    }
}
