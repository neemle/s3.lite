use crate::cmd::*;

/// The contexts a site replication system reads besides its own state (IAM, config, bucket metadata, notification,
/// replication, infrastructure).
#[derive(Clone, Copy)]
pub struct SrDeps {
    pub iam: &'static IamState,
    pub cfg: HostPorts<'static>,
    pub buckets: &'static BucketsState,
    pub notify: &'static NotifyState,
    pub repl: &'static ReplState,
    pub infra: &'static InfraState,
    /// The whole state, for the helpers that read more contexts (net performance tests).
    pub app: &'static AppState,
}

impl SrDeps {
    pub fn of(app: &'static AppState) -> SrDeps {
        SrDeps { iam: &app.iam, cfg: app.host_ports(), buckets: &app.buckets, notify: &app.notify, repl: &app.repl, infra: &app.infra, app }
    }
}
